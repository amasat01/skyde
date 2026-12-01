"""The host as a child process: the one thing the suite is pointed at.

`HOST_CMD` is the command that starts a host: the Rust host built by `make host` (`native/target/
release/skyde-host`), its service halves on this test process's Python. `SKYDE_HOST_CMD` overrides
it, so the same tests run against any implementation that takes the same options.
"""

import asyncio
import os
import pathlib
import re
import shlex
import sys

from .socket import PageSocket

ROOT = pathlib.Path(__file__).resolve().parents[2]
BUILT_HOST = ROOT / "native/target/release/skyde-host"
HOST_CMD = shlex.split(os.environ.get("SKYDE_HOST_CMD") or "") or [
    str(BUILT_HOST),
    "--python",
    sys.executable,
]
STOP_AFTER = 5  # seconds the host gets to stop on SIGINT before it is killed

# The host runs under this guard, whatever its command. The guard's stdin is a pipe from the test
# process: when that pipe closes (the test stops the host, or the test process dies, however hard)
# the guard sends the host SIGINT and, if it has not ended after STOP_AFTER seconds, SIGKILL.
# Job control (`set -m`) is on because a non-interactive shell otherwise starts a background
# command with SIGINT ignored, and a host that inherits that never sees the SIGINT; it also gives
# the host its own process group, so the final SIGKILL takes the host's children with it. The pipe
# is read on fd 3 so that it never depends on what the shell gives a background list as stdin.
GUARD = f"""
set -m
exec 3<&0
"$@" </dev/null 3<&- &
host=$!
echo "host pid $host"
(
  /bin/cat <&3 >/dev/null
  kill -INT $host 2>/dev/null
  waited=0
  while kill -0 $host 2>/dev/null && [ $waited -lt {STOP_AFTER * 10} ]; do
    /bin/sleep 0.1
    waited=$((waited + 1))
  done
  kill -KILL -$host 2>/dev/null
) 3<&3 &
wait $host
"""


class HostProcess:
    """A host started on a deck (or folder, or nothing) in a `World`; use as `async with`."""

    def __init__(self, world, deck=None, plugins=None):
        """Prepare to start the host for `deck`; `plugins` is the folder it discovers plugins in."""
        self.world, self.deck, self.plugins = world, deck, plugins
        self.proc = self.url = None
        self.port, self.token = 0, ""  # the host's own, read from its URL line by start()
        self.pid = 0  # the host's own process (the guard's child), read by start()
        self.sockets, self.log = [], []

    def argv(self):
        """The command line of the host; refuses by name when the default host is not built."""
        if HOST_CMD[0] == str(BUILT_HOST) and not BUILT_HOST.is_file():
            raise RuntimeError(f"no host at {BUILT_HOST}: build it with `make host`")
        argv = [*HOST_CMD, "--port", "0", "--no-browser", "--share-bind", "127.0.0.1"]
        argv += ["--appearance", "off"]
        if self.plugins:
            argv += ["--plugins", str(self.plugins)]
        return [*argv, str(self.deck)] if self.deck else argv

    async def start(self):
        """Start the host and read the URL it prints, token included.

        Lines printed before the URL (a skipped plugin, say) are kept in `log`.
        """
        self.proc = await asyncio.create_subprocess_exec(
            "/bin/sh",  # by path: a test may give the world a PATH without /bin
            "-c",
            GUARD,
            "guard",
            *self.argv(),
            cwd=ROOT,
            env=self.world.env,
            stdin=asyncio.subprocess.PIPE,
            stdout=asyncio.subprocess.PIPE,
            stderr=asyncio.subprocess.STDOUT,
        )
        found = await asyncio.wait_for(self.read_until_url(), 30)
        self.port, self.token = int(found[1]), found[2]
        self.drain = asyncio.ensure_future(self.read_log())
        return self

    async def read_until_url(self):
        """Read output lines until the URL line; return its match (and note the host's pid)."""
        while line := await self.proc.stdout.readline():
            text = line.decode()
            self.log.append(text)
            pid = re.fullmatch(r"host pid (\d+)", text.strip())
            if pid:
                self.pid = int(pid[1])
            found = re.fullmatch(r"http://127\.0\.0\.1:(\d+)/\?token=(\S+)", text.strip())
            if found:
                self.url = text.strip()
                return found
        raise AssertionError(f"the host ended without printing a URL; it said {self.log!r}")

    async def read_log(self):
        """Keep the host's output in `log` so that its pipe never fills."""
        async for line in self.proc.stdout:
            self.log.append(line.decode())

    async def socket(self, role="editor"):
        """A page socket on the host, connected and past its `hello`."""
        page = await PageSocket.connect(self.port, self.token, role)
        self.sockets.append(page)
        return page

    async def stop(self):
        """Stop the host: the guard sends it SIGINT, and SIGKILL after `STOP_AFTER` seconds.

        The host closes its pages itself, which is what the sockets here then see; they are closed
        last.
        """
        self.proc.stdin.close()
        await asyncio.wait_for(self.proc.wait(), STOP_AFTER + 5)
        await self.drain
        for page in self.sockets:
            await page.close()
        self.proc.stdout._transport.close()  # the pipe of a stopped child is closed, not left to gc

    async def __aenter__(self):
        """Start the host."""
        return await self.start()

    async def __aexit__(self, *exc):
        """Stop the host."""
        await self.stop()
