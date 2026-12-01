"""A planted machine: the home, the PATH and the ssh targets a host process runs against.

Nothing here touches the real home: the host gets a temporary HOME holding `.ssh/` (config,
known_hosts, a user key) and `.cache/`, and a `bin/` folder first on its PATH holding a `python3`
that starts the fake kernel where the host asks for ipykernel and is the real interpreter for
every other use.
"""

import asyncio
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile
import threading
import time

import asyncssh

from .hostproc import STOP_AFTER
from .sshserver import SshServer

KERNEL = pathlib.Path(__file__).with_name("fakekernel.py")
OWNER_FILE = ".owner"  # in a world's tmux folder: the pid of the process that made it
ABANDONED_AFTER = 24 * 3600  # seconds; a folder without an owner file older than this is stale

# `-I` keeps this folder (which holds a module named `socket`) off the kernel's import path.
FAKE_PYTHON = f"""#!/bin/sh
if [ "$1" = "-m" ] && [ "$2" = "ipykernel_launcher" ]; then
  shift 2
  exec "{sys.executable}" -I "{KERNEL}" "$@"
fi
exec "{sys.executable}" "$@"
"""


class World:
    """A temporary machine; `close()` (or leaving its `with`) stops what it started."""

    def __init__(self, tmp_path):
        """Plant the home, the fake `python3` and an empty ssh config under `tmp_path`."""
        root = self.root = pathlib.Path(tmp_path)
        self.home = root / "home"
        ssh = self.home / ".ssh"
        ssh.mkdir(parents=True)
        (self.home / ".cache").mkdir()
        (ssh / "config").write_text("")
        (ssh / "known_hosts").write_text("")
        self.user_key = asyncssh.generate_private_key("ssh-ed25519")
        self.user_key.write_private_key(ssh / "id_ed25519")
        bin_dir = root / "bin"
        bin_dir.mkdir()
        (bin_dir / "python3").write_text(FAKE_PYTHON)
        (bin_dir / "python3").chmod(0o755)
        # tmux keeps one server per socket folder, and that server's environment (PATH, HOME) is
        # what its sessions run in: a folder of its own per world keeps worlds apart. A unix socket
        # path must fit in 104 bytes, so it cannot sit under a long `tmp_path`.
        self.tmux_dir = tempfile.mkdtemp(
            prefix=""
        )  # no prefix: the redirect's own name leaves no room
        mark_owner(self.tmux_dir)
        self.tmux = shutil.which("tmux")  # found now: a test may narrow the PATH later
        self.env = {
            **{k: v for k, v in os.environ.items() if not k.startswith(("TMUX", "SSH_AUTH"))},
            "HOME": str(self.home),
            "PATH": f"{bin_dir}:{os.environ['PATH']}",
            "TMUX_TMPDIR": self.tmux_dir,
        }
        self.servers, self._loop, self._thread = [], None, None

    def path(self, rel):
        """The path of `rel` in the home."""
        return self.home / rel

    def plant(self, rel, text):
        """Write the file `rel` of the home with `text`, making its folders; return its path."""
        path = self.path(rel)
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)
        return path

    def read(self, rel):
        """The text of the file `rel` of the home."""
        return self.path(rel).read_text()

    def run(self, coroutine, timeout=20):
        """Run `coroutine` on the world's own event-loop thread and return its result.

        The thread keeps the world's servers alive whatever loop (or none) the test runs on.
        """
        if self._loop is None:
            self._loop = asyncio.new_event_loop()
            self._thread = threading.Thread(target=self._loop.run_forever, daemon=True)
            self._thread.start()
        return asyncio.run_coroutine_threadsafe(coroutine, self._loop).result(timeout)

    def ssh_alias(self, name, password=None, cut_after=None):
        """Start a fake ssh server serving the home and add the `Host` block `name` for it.

        The server accepts the world's user key, or only `password` when given. With `cut_after` it
        drops the connection once a command has been sent that many bytes of stdin (see
        `SshServer`). Its host key is in `known_hosts`. Returns `name`, the `host` of an ssh target.
        """
        server = self.run(
            SshServer(self.home, password, self.env, self.user_key, cut_after).start()
        )
        self.servers.append(server)
        block = f"Host {name}\n  HostName 127.0.0.1\n  Port {server.port}\n  User demo\n"
        if password is not None:
            block += "  PreferredAuthentications password\n  PubkeyAuthentication no\n"
        with open(self.home / ".ssh" / "config", "a") as config:
            config.write(block)
        with open(self.home / ".ssh" / "known_hosts", "a") as known_hosts:
            known_hosts.write(server.known_hosts_line())
        return name

    def close(self):
        """Stop the ssh servers and the loop thread, end the world's tmux server and remove it."""
        if self._loop is not None:
            self.run(self.shut_down_servers())
            self._loop.call_soon_threadsafe(self._loop.stop)
            self._thread.join(10)
            self._loop.close()
        if self.tmux:
            subprocess.run([self.tmux, "kill-server"], env=self.env, capture_output=True)
        shutil.rmtree(self.tmux_dir, ignore_errors=True)

    async def shut_down_servers(self):
        """Stop the ssh servers, then let what they still run finish before the loop stops.

        A server's terminal child is awaited in a worker thread (`LocalPty.close`); a loop that
        stops first leaves that coroutine to be collected, and warned about, in a later test.
        """
        for server in self.servers:
            await server.stop()
        pending = [t for t in asyncio.all_tasks() if t is not asyncio.current_task()]
        _, stuck = await asyncio.wait(pending, timeout=STOP_AFTER) if pending else (None, [])
        for task in stuck:
            task.cancel()
        await asyncio.gather(*stuck, return_exceptions=True)

    def __enter__(self):
        """The world itself."""
        return self

    def __exit__(self, *exc):
        """Close the world."""
        self.close()


def mark_owner(folder):
    """Record in `folder` that this process made it, so a later run can tell it is abandoned."""
    pathlib.Path(folder, OWNER_FILE).write_text(str(os.getpid()))


def _owner_is_gone(folder, needs_owner):
    """Whether the process that made `folder` has ended.

    A folder with no owner file counts as abandoned once it is a day old, unless `needs_owner`
    (a folder whose name alone does not say it is ours).
    """
    try:
        pid = int(pathlib.Path(folder, OWNER_FILE).read_text())
    except (FileNotFoundError, ValueError):
        return not needs_owner and time.time() - os.stat(folder).st_mtime > ABANDONED_AFTER
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return True
    except PermissionError:  # the pid exists, owned by someone else
        return False
    return False


def sweep_stale_worlds(root):
    """End the tmux servers and remove the folders that killed test runs left in `root`.

    A run killed before its teardown leaves its worlds' tmux servers (and their kernels) alive.
    Folders named `skyde*` are the per-test redirects; the worlds' tmux folders sit inside them.
    A folder is removed only when its owner pid is dead. One whose owner is alive is never
    touched: another run, in another work tree, may be using it right now. Returns how many
    folders were removed.
    """
    removed = 0
    for entry in pathlib.Path(root).glob("skyde*"):
        if not entry.is_dir() or not _owner_is_gone(entry, True):
            continue
        for folder in [entry, *(sub for sub in entry.iterdir() if sub.is_dir())]:
            subprocess.run(
                ["tmux", "kill-server"],
                env={**os.environ, "TMUX_TMPDIR": str(folder)},
                capture_output=True,
            )
        shutil.rmtree(entry, ignore_errors=True)
        removed += 1
    return removed
