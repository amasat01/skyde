"""Smoke tests of the harness pieces: each one works against a real host process."""

import asyncio
import os
import shutil
import signal
import socket
import subprocess
import sys
import time

from tests.harness.hostproc import GUARD, ROOT, STOP_AFTER, HostProcess
from tests.harness.proxy import Proxy
from tests.harness.socket import PageSocket
from tests.harness.world import World

LOCAL = {"kind": "local", "host": "", "python": "python3", "session": "smoke"}


async def connected(host, target):
    """A page socket of `host` that has connected `target` and sees an idle kernel."""
    page = await host.socket()
    await page.op(op="connect", target=target)
    await page.wait("state", conn="connected", kernel="idle", timeout=60)
    return page


async def run(page, cell, code):
    """Execute `code` as `cell`; return its output events and its `done`."""
    await page.op(op="execute", cell=cell, code=code)
    done = await page.wait("done", cell=cell)
    return [e for e in page.events if e["ev"] == "output" and e["cell"] == cell], done


async def test_a_host_process_starts_and_serves_hello(world):
    async with HostProcess(world, world.plant("talk.md", "# A\n")) as host:
        page = await host.socket()
        assert page.events[0]["ev"] == "hello"
        assert page.events[0]["state"]["conn"] == "disconnected"
        assert host.token in host.url


async def test_a_local_connect_reaches_the_fake_kernel_and_scripts_answer(world):
    async with HostProcess(world, world.plant("talk.md", "# A\n")) as host:
        page = await connected(host, LOCAL)
        outputs, done = await run(page, "c1", "print('stream')")
        assert [o["content"]["text"] for o in outputs] == ["hello \x1b[31mred\x1b[0m\n"]
        assert done["status"] == "ok"
        outputs, done = await run(page, "c2", "x = 2 + 2")
        assert outputs == [] and done["status"] == "ok"  # no keyword: the real kernel ran it
        await page.op(op="disconnect")
        await page.wait("state", conn="disconnected")


async def test_interrupting_the_ticker_ends_it_aborted(world):
    async with HostProcess(world, world.plant("talk.md", "# A\n")) as host:
        page = await connected(host, LOCAL | {"session": "tick"})
        await page.op(op="execute", cell="t", code="ticker")
        await page.wait("output", cell="t")
        await page.op(op="interrupt")
        assert (await page.wait("done", cell="t"))["status"] == "aborted"
        await page.op(op="disconnect")
        await page.wait("state", conn="disconnected")


async def test_an_ssh_alias_target_connects_through_the_fake_server(world):
    alias = world.ssh_alias("alpha")
    async with HostProcess(world, world.plant("talk.md", "# A\n")) as host:
        page = await connected(host, {**LOCAL, "kind": "ssh", "host": alias, "session": "far"})
        outputs, done = await run(page, "r1", "print('stream')")
        assert outputs and done["status"] == "ok"
        await page.op(op="disconnect")
        await page.wait("state", conn="disconnected")


async def test_the_proxy_records_an_op_and_injects_an_event(world):
    async with HostProcess(world, world.plant("talk.md", "# A\n")) as host:
        proxy = await Proxy(f"http://127.0.0.1:{host.port}").start()
        try:
            page = await PageSocket.connect(proxy.port, host.token)
            await page.op(op="interrupt")
            await proxy.inject({"ev": "note", "text": "injected"})
            assert (await page.wait("note"))["text"] == "injected"
            assert proxy.ops == [{"op": "interrupt"}]
            assert proxy.events[0]["ev"] == "hello"
            await page.close()
        finally:
            await proxy.stop()


async def test_lines_printed_before_the_url_are_kept_not_taken_for_it(world):
    plugins = world.root / "plugins"
    (plugins / "bad").mkdir(parents=True)
    (plugins / "bad" / "manifest.json").write_text("{")
    async with HostProcess(world, world.plant("talk.md", "# A\n"), plugins) as host:
        assert host.url.startswith("http://127.0.0.1:")
        assert any(line.startswith("plugin skipped") for line in host.log)


def test_the_guard_keeps_its_command_running_until_its_pipe_closes():
    """The guard must not stop the host on its own: only the closing pipe ends it."""
    guard = subprocess.Popen(
        ["/bin/sh", "-c", GUARD, "guard", "sleep", "60"],
        stdin=subprocess.PIPE,
        start_new_session=True,
    )
    try:
        time.sleep(STOP_AFTER + 2)  # longer than a SIGINT plus the wait before SIGKILL
        assert guard.poll() is None
        guard.stdin.close()
        assert guard.wait(STOP_AFTER + 5) != 0  # sleep ends by the signal, not by itself
    finally:
        if guard.poll() is None:
            os.killpg(guard.pid, signal.SIGKILL)


async def test_a_stopped_host_ends_by_its_own_sigint_not_by_the_kill(world):
    """The guard's SIGINT reaches the host, which closes down cleanly (exit 0) before the kill."""
    host = HostProcess(world, world.plant("talk.md", "# A\n"))
    await host.start()
    started = time.monotonic()
    await host.stop()
    assert host.proc.returncode == 0 and time.monotonic() - started < STOP_AFTER


CHILD = """
import asyncio, sys, tempfile, pathlib
from tests.harness.hostproc import HostProcess
from tests.harness.world import World

async def main(world):
    host = HostProcess(world, world.plant("talk.md", "# A\\n"))
    await host.start()
    print(host.port, flush=True)
    await asyncio.sleep(600)

with World(pathlib.Path(tempfile.mkdtemp())) as world:
    asyncio.run(main(world))
"""


def serves(port):
    """True when something accepts connections on the loopback `port`."""
    try:
        socket.create_connection(("127.0.0.1", port), timeout=1).close()
    except OSError:
        return False
    return True


def test_a_host_does_not_outlive_a_test_process_that_was_killed_hard(tmp_path):
    child = subprocess.Popen(
        [sys.executable, "-c", CHILD],
        cwd=ROOT,
        env={**os.environ, "PYTHONPATH": str(ROOT)},
        stdout=subprocess.PIPE,
        text=True,
    )
    try:
        port = int(child.stdout.readline())
        assert serves(port)
        child.kill()  # no teardown runs in the child
        child.wait()
        deadline = time.monotonic() + 15
        while serves(port) and time.monotonic() < deadline:
            time.sleep(0.2)
        assert not serves(port)
    finally:
        child.kill()
        child.wait()
        child.stdout.close()
        shutil.rmtree(tmp_path / "x", ignore_errors=True)


async def test_closing_a_world_leaves_no_task_of_its_ssh_servers_pending(tmp_path):
    world = World(tmp_path)
    alias = world.ssh_alias("alpha")
    loop = world._loop
    async with HostProcess(world, world.plant("talk.md", "# A\n")) as host:
        page = await connected(host, {**LOCAL, "kind": "ssh", "host": alias, "session": "pty"})
        await page.op(op="term_open", cols=80, rows=24)  # the server holds a terminal child
        await page.wait("term_output")
    world.close()
    assert loop.is_closed()
    assert not [task for task in asyncio.all_tasks(loop) if not task.done()]
