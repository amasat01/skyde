"""A fake SSH server on loopback: generated keys, commands run as local subprocesses.

Never reads ~/.ssh. `World.ssh_alias` starts one for a host process to reach through its ssh
config.
"""

import asyncio
import fcntl
import logging
import os
import pty
import struct
import subprocess
import termios

import asyncssh

PTY_READ = 65536  # bytes read from the pty master at a time

# The handler must drain the child's output before exiting: asyncssh force-closes the WHOLE
# connection when a late channel write fails (a lost write shows up as a rare "SSH connection
# closed" failure). Crashes stay in the captured log.
logging.getLogger("asyncssh").setLevel(logging.INFO)
LOG = logging.getLogger("tests.sshserver")


class Pty:
    """A command on a pseudo-terminal, its master read through the event loop.

    Closing it hangs the command up (a tmux client detaches).
    """

    def __init__(self, command, cols, rows, home, env):
        """Run `command` in `home` with a fresh pty as its controlling terminal."""
        self.master, slave = pty.openpty()
        self.resize(cols, rows)
        self.proc = subprocess.Popen(
            "exec " + command,
            shell=True,
            stdin=slave,
            stdout=slave,
            stderr=slave,
            cwd=home,
            env=env,
            start_new_session=True,
            preexec_fn=lambda: fcntl.ioctl(0, termios.TIOCSCTTY, 0),  # tmux needs a controlling tty
        )
        os.close(slave)
        self.queue, self.ended, self.loop = asyncio.Queue(), False, asyncio.get_running_loop()
        self.loop.add_reader(self.master, self._ready)

    def _ready(self):
        """Event-loop callback: queue what the command wrote; b"" marks the end."""
        try:
            data = os.read(self.master, PTY_READ)
        except OSError:
            data = b""
        if not data:
            self.loop.remove_reader(self.master)
        self.queue.put_nowait(data)

    async def read(self):
        """The next chunk of output; b"" once the terminal ended."""
        return b"" if self.ended else await self.queue.get()

    def write(self, data):
        """Send keystrokes to the command."""
        os.write(self.master, data)

    def resize(self, cols, rows):
        """Tell the pty its new size."""
        fcntl.ioctl(self.master, termios.TIOCSWINSZ, struct.pack("HHHH", rows, cols, 0, 0))

    async def close(self):
        """Hang the command up; kill it if it ignores SIGTERM for 3 s."""
        self.ended = True
        self.loop.remove_reader(self.master)
        os.close(self.master)
        if self.proc.poll() is None:
            self.proc.terminate()
        try:
            await asyncio.wait_for(asyncio.to_thread(self.proc.wait), 3)
        except asyncio.TimeoutError:
            self.proc.kill()
            await asyncio.to_thread(self.proc.wait)


class SshServer:
    """A throwaway SSH server on loopback that serves `home` as the user's home."""

    def __init__(self, home, password=None, env=None, user_key=None, cut_after=None):
        """Prepare the server.

        `password` None means key authentication with `user_key` (a fresh one when not given).
        `env` is the environment of the commands it runs (default: this process's), so a command
        finds the same planted `python3` as a local one; HOME is always `home`.
        `cut_after`, when given, drops the client's connection as soon as one channel has had that
        many bytes written to its command's stdin: the command receives exactly that many and the
        rest is lost, so a cut lands at the same byte of a transfer every time.
        """
        self.cut_after = cut_after
        self.home, self.password, self.conns, self.forwards = str(home), password, [], []
        self.stopped = False
        self.env = dict(os.environ if env is None else env)
        self.user_key = user_key or asyncssh.generate_private_key("ssh-ed25519")
        self.host_key = asyncssh.generate_private_key("ssh-ed25519")

    async def start(self):
        """Start listening on a free loopback port."""
        outer = self

        class Srv(asyncssh.SSHServer):
            def connection_made(self, conn):
                self.conn = conn
                outer.conns.append(conn)

            def begin_auth(self, username):
                return True

            def password_auth_supported(self):
                return outer.password is not None

            def validate_password(self, username, password):
                return password == outer.password

            def connection_requested(self, dest_host, dest_port, orig_host, orig_port):
                if dest_host != "127.0.0.1":
                    return False
                return outer._forward(self.conn, dest_host, dest_port)

        async def handle(process):
            try:
                await _handle(process)
            except asyncio.CancelledError:
                raise
            except Exception:
                LOG.exception("in-process ssh server handler crashed on %r", process.command)
                raise

        async def pump(src, dst):
            while data := await src.read(65536):
                dst.write(data)
                await dst.drain()

        async def feed(src, proc, conn):
            written = 0
            while data := await src.read(65536):
                if self.cut_after is not None and written + len(data) >= self.cut_after:
                    proc.stdin.write(data[: self.cut_after - written])
                    proc.stdin.close()
                    await proc.wait()  # the command has taken every byte it will ever get
                    conn.abort()
                    return
                proc.stdin.write(data)
                written += len(data)
            proc.stdin.close()

        async def _handle_pty(process):
            """Handle a command that comes with a PTY request.

            Run it on a PTY (the terminal tests attach tmux this way).
            """
            cols, rows, *_ = process.get_terminal_size()
            pt = Pty(
                process.command,
                cols,
                rows,
                self.home,
                {**self.env, "HOME": self.home, "TERM": process.get_terminal_type()},
            )

            async def feed_pty():
                while True:
                    try:
                        data = await process.stdin.read(65536)
                    except asyncssh.TerminalSizeChanged as e:
                        pt.resize(e.width, e.height)
                        continue
                    if not data:
                        return
                    pt.write(data)

            feeder = asyncio.ensure_future(feed_pty())
            try:
                while data := await pt.read():
                    process.stdout.write(data)
                    await process.stdout.drain()
                process.exit(0)
            except (
                OSError,
                asyncssh.Error,
            ):  # the client closed first: a late write must not kill the connection
                pass
            finally:
                feeder.cancel()
                await pt.close()
                process.close()
                await process.wait_closed()

        async def _handle(process):
            if process.get_terminal_type():
                return await _handle_pty(process)
            # Every byte of the child's output must be written to the channel BEFORE exit/close: a
            # late write raises inside an asyncssh feeder task, which tears down the whole
            # connection (the old rare red).
            proc = await asyncio.create_subprocess_shell(
                process.command,
                cwd=self.home,
                env={**self.env, "HOME": self.home},
                stdin=asyncio.subprocess.PIPE,
                stdout=asyncio.subprocess.PIPE,
                stderr=asyncio.subprocess.PIPE,
            )
            pumps = [
                asyncio.ensure_future(pump(proc.stdout, process.stdout)),
                asyncio.ensure_future(pump(proc.stderr, process.stderr)),
            ]
            inp = asyncio.ensure_future(feed(process.stdin, proc, process.channel.get_connection()))
            closed = asyncio.ensure_future(process.wait_closed())
            done = asyncio.ensure_future(proc.wait())
            try:
                await asyncio.wait([done, closed], return_when=asyncio.FIRST_COMPLETED)
                if not done.done():  # client went away first
                    proc.kill()
                rc = await proc.wait()
                await asyncio.wait_for(asyncio.gather(*pumps, return_exceptions=True), 5)
                process.exit(rc)
            finally:
                for t in (inp, closed, done, *pumps):
                    t.cancel()
                if proc.returncode is None:
                    proc.kill()
                    await proc.wait()
                process.close()
                await process.wait_closed()  # asyncssh awaits its Queue.join cleanup tasks here

        keys = (
            None
            if self.password is not None
            else asyncssh.import_authorized_keys(self.user_key.export_public_key().decode())
        )
        self.server = await asyncssh.listen(
            "127.0.0.1",
            0,
            server_host_keys=[self.host_key],
            authorized_client_keys=keys,
            server_factory=Srv,
            process_factory=handle,
            encoding=None,
        )
        self.port = self.server.sockets[0].getsockname()[1]
        return self

    async def _forward(self, conn, host, port):
        """Connect a forwarded channel to `host`:`port`; the forwarder is kept until stop().

        asyncssh drops, unclosed, a forwarder whose connect finishes after the SSH connection
        closed (channel.py, _finish_open_request): a client that reconnects its forwarded ports
        while it disconnects does exactly that, and the socket's ResourceWarning would fail a later
        test. Keeping every forwarder lets stop() close it; one that connects after stop() is
        closed at once.
        """
        forwarder = await conn.forward_connection(host, port)
        self.forwards.append(forwarder)
        if self.stopped:
            forwarder.close()
        return forwarder

    async def stop(self):
        """Close the listener, every open connection and every forwarded socket."""
        self.server.close()
        for c in self.conns:
            c.close()
        for c in self.conns:
            await c.wait_closed()
        await self.server.wait_closed()
        self.stopped = True
        for forwarder in self.forwards:  # last: a connect may finish while the connections close
            forwarder.close()

    def known_hosts_line(self):
        """The `known_hosts` entry that trusts this server's host key."""
        return f"[127.0.0.1]:{self.port} {self.host_key.export_public_key().decode().strip()}\n"
