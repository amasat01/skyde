"""Tests of one kernel session over a local or ssh target.

They cover execution, interrupt, restart, reconnect, metrics and refusals, through the page socket.
"""

import asyncio
import base64
import os
import shlex
import shutil
import struct
import subprocess
import sys
import tempfile
import zlib

import pytest
from hosthelp import connect, run, until

KINDS = ["local", "ssh"]
PNG = base64.b64encode(
    b"\x89PNG\r\n\x1a\n"
    + b"".join(
        struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d))
        for t, d in [
            (b"IHDR", struct.pack(">IIBBBBB", 1, 1, 8, 2, 0, 0, 0)),
            (b"IDAT", zlib.compress(b"\x00\xff\x00\x00")),
            (b"IEND", b""),
        ]
    )
).decode()


async def refused_connect(page, target, message):
    """Connect `target`; the host answers an `error` for `connect` containing `message`."""
    await page.op(op="connect", target=target)
    event = await page.wait("error", op="connect", timeout=40)
    assert message in event["msg"], event
    assert not [e for e in page.events if e["ev"] == "state" and e["conn"] == "connected"]
    return event


def executable(path, script):
    """Write `script` at `path` as an executable file."""
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(script)
    path.chmod(0o755)
    return path


@pytest.mark.parametrize("kind", KINDS)
async def test_a_cell_returns_stream_rich_and_error_outputs(hosted, kind):
    _, page, target = await hosted(kind)
    await connect(page, target)
    out, done = await run(page, "x = 41\nprint('hello')\nx + 1")
    assert [o["type"] for o in out] == ["stream", "execute_result"]
    assert (
        out[0]["content"]["text"] == "hello\n" and out[1]["content"]["data"]["text/plain"] == "42"
    )
    assert done["status"] == "ok" and done["count"] == 1 and done["ms"] > 0
    out, done = await run(
        page,
        "from IPython.display import Image, display\nimport base64\n"
        f"display(Image(data=base64.b64decode('{PNG}')))",
    )
    assert [o["type"] for o in out] == ["display_data"] and "image/png" in out[0]["content"]["data"]
    assert (await run(page, "1/0"))[1]["status"] == "error"
    await page.wait("state", kernel="idle")


@pytest.mark.parametrize("kind", KINDS)
async def test_interrupt_stops_a_running_cell_with_a_keyboard_interrupt(hosted, kind):
    _, page, target = await hosted(kind)
    await connect(page, target)
    code = "import time\nprint('started', flush=True)\ntime.sleep(30)"
    await page.op(op="execute", cell="slow", code=code)
    await page.wait("output", cell="slow")  # the code prints first, so it is running
    await page.op(op="interrupt")
    done = await page.wait("done", cell="slow", timeout=15)
    assert done["status"] == "error"
    assert any(
        e["ev"] == "output"
        and e["type"] == "error"
        and e["content"]["ename"] == "KeyboardInterrupt"
        for e in page.events
    )


@pytest.mark.parametrize("kind", KINDS)
async def test_an_interrupt_asked_while_the_cell_waits_behind_a_silent_run_reaches_the_cell(
    hosted, kind
):
    _, page, target = await hosted(kind)
    await connect(page, target)
    await page.op(op="setup", code="import time\ntime.sleep(3)")  # the cell queues behind this
    await page.op(op="execute", cell="c", code="import time\ntime.sleep(60)")
    await page.op(op="interrupt")
    done = await page.wait("done", cell="c", timeout=20)  # not after the 60 s sleep
    assert done["status"] == "error" and done["ms"] < 30000
    errors = [e for e in page.events if e["ev"] == "output" and e["type"] == "error"]
    assert [e["content"]["ename"] for e in errors] == ["KeyboardInterrupt"]
    assert not [e for e in page.events if e["ev"] == "error" and e.get("op") == "setup"]


@pytest.mark.parametrize("kind", KINDS)
async def test_restart_clears_the_kernel_state(hosted, kind):
    _, page, target = await hosted(kind)
    await connect(page, target)
    await run(page, "x = 1")
    await page.op(op="restart")
    await page.wait("state", kernel="starting")
    await page.wait("state", kernel="idle", timeout=40)
    out, done = await run(page, "x")
    assert done["status"] == "error" and out[-1]["content"]["ename"] == "NameError"


@pytest.mark.parametrize("kind", KINDS)
async def test_the_hosts_metrics_agent_ends_with_the_connection(hosted, kind):
    world, page, target = await hosted(kind)
    await connect(page, target)
    watched = f"skyde_agent.py --watch {os.path.realpath(world.home)}"

    def agents():
        found = subprocess.run(["pgrep", "-f", watched], capture_output=True, text=True)
        return found.stdout.split()

    await until(agents)
    await page.op(op="disconnect")
    await page.wait("state", conn="disconnected")
    await until(lambda: not agents(), 15)


def agent_string(data):
    """`data` as an ssh-agent protocol string: its length, then its bytes."""
    return struct.pack(">I", len(data)) + data


async def serve_agent(path, key):
    """A minimal ssh-agent on the unix socket `path` that holds `key` and signs with it."""

    async def serve(reader, writer):
        try:
            while True:
                size = struct.unpack(">I", await reader.readexactly(4))[0]
                body = await reader.readexactly(size)
                kind, payload = body[0], body[1:]
                if kind == 11:  # which keys do you hold
                    answer = bytes([12]) + struct.pack(">I", 1)
                    answer += agent_string(key.public_data) + agent_string(b"test key")
                elif kind == 13:  # sign this: key blob, data, flags
                    blob_size = struct.unpack(">I", payload[:4])[0]
                    rest = payload[4 + blob_size :]
                    data = rest[4 : 4 + struct.unpack(">I", rest[:4])[0]]
                    answer = bytes([14]) + agent_string(key.sign(data, key.sig_algorithms[0]))
                else:
                    answer = bytes([5])
                writer.write(struct.pack(">I", len(answer)) + answer)
                await writer.drain()
        except (asyncio.IncompleteReadError, ConnectionError):
            pass
        finally:
            writer.close()

    return await asyncio.start_unix_server(serve, path)


async def test_an_ssh_agents_key_logs_in_when_no_key_file_does(hosting):
    folder = tempfile.mkdtemp(prefix="ag")  # a unix socket path must stay short
    socket_path = folder + "/agent"
    world, page, target, _ = await hosting.start("ssh", env={"SSH_AUTH_SOCK": socket_path})
    world.path(".ssh/id_ed25519").unlink()  # the key is now only in the agent
    await refused_connect(page, target, "authentication to target failed")  # no agent yet
    server = await serve_agent(socket_path, world.user_key)
    try:
        assert (await connect(page, target))["conn"] == "connected"
    finally:
        server.close()
        shutil.rmtree(folder)


async def test_ssh_reconnect_keeps_kernel_and_loses_running_cell(hosted):
    world, page, target = await hosted("ssh")
    await connect(page, target)
    await run(page, "x = 7")
    code = "import time\nprint('started', flush=True)\ntime.sleep(4)"
    await page.op(op="execute", cell="slow", code=code)
    await page.wait("output", cell="slow")

    async def cut():
        for connection in world.servers[0].conns:
            connection.abort()

    world.run(cut())
    await page.wait("state", conn="reconnecting", timeout=40)
    await page.wait("state", conn="connected", timeout=40)
    done = next(e for e in page.events if e["ev"] == "done" and e["cell"] == "slow")
    assert done["status"] == "lost"
    out, _ = await run(page, "x")  # queued behind the still-running sleep
    assert out[0]["content"]["data"]["text/plain"] == "7"


@pytest.mark.parametrize("kind", KINDS)
async def test_a_kernel_in_a_session_of_an_earlier_release_is_found_again_under_the_new_name(
    hosted, kind
):
    world, page, target = await hosted(kind)
    await connect(page, target)
    await run(page, "x = 7")
    name = target["session"]
    subprocess.run(
        ["tmux", "rename-session", "-t", f"=skyde-{name}", f"mv-{name}"],
        check=True,
        env=world.env,
    )
    await page.op(op="disconnect")
    await page.wait("state", conn="disconnected")
    await connect(page, target)
    out, _ = await run(page, "x")
    assert out[0]["content"]["data"]["text/plain"] == "7"  # the same kernel, not a new one
    names = subprocess.run(
        ["tmux", "list-sessions", "-F", "#{session_name}"],
        check=True,
        capture_output=True,
        text=True,
        env=world.env,
    ).stdout.split()
    assert names == [f"skyde-{name}"]


def tmux_sessions(world):
    """The names of the tmux sessions on the world's tmux server (none when it is not running)."""
    listed = subprocess.run(
        ["tmux", "list-sessions", "-F", "#{session_name}"],
        capture_output=True,
        text=True,
        env=world.env,
    )
    return listed.stdout.split()


@pytest.mark.parametrize("kind", KINDS)
async def test_stopping_the_host_shuts_its_kernel_down_and_ends_the_tmux_session(hosting, kind):
    world, page, target, _ = await hosting.start(kind)
    await connect(page, target)
    await run(page, "x = 7")
    assert f"skyde-{target['session']}" in tmux_sessions(world)
    await hosting.last_host.stop()  # what quitting the app does: the host gets SIGINT
    assert f"skyde-{target['session']}" not in tmux_sessions(world)


@pytest.mark.parametrize("kind", KINDS)
async def test_the_hosts_data_folder_of_an_earlier_release_is_renamed_at_the_first_connect(
    hosted, kind
):
    world, page, target = await hosted(kind)
    world.plant(".mac_visualize/keep.txt", "kept")
    await connect(page, target)
    assert world.read(".skyde/keep.txt") == "kept"
    assert not world.path(".mac_visualize").exists()
    assert not [e for e in page.events if e["ev"] == "error"]


@pytest.mark.parametrize("kind", KINDS)
async def test_with_both_data_folders_on_the_host_the_new_one_is_kept_and_the_user_is_told(
    hosted, kind
):
    world, page, target = await hosted(kind)
    world.plant(".mac_visualize/old.txt", "old")
    world.plant(".skyde/new.txt", "new")
    await page.op(op="connect", target=target)
    told = await page.wait("error", op=None)
    await page.wait("state", conn="connected", kernel="idle", timeout=40)
    assert "~/.mac_visualize" in told["msg"]
    assert world.read(".mac_visualize/old.txt") == "old"
    assert world.read(".skyde/new.txt") == "new"


async def test_a_missing_tmux_is_reported_before_the_kernel_starts(hosting):
    _, page, target, _ = await hosting.start("local", env={"PATH": "/usr/bin:/bin"})
    await refused_connect(page, target, "tmux")


async def test_a_missing_ipykernel_is_reported_before_the_kernel_starts(hosted):
    world, page, target = await hosted("local")
    python = executable(world.path("nopy"), "#!/bin/sh\nexit 1\n")
    await refused_connect(page, {**target, "python": str(python)}, "ipykernel")


async def test_metrics_events_carry_the_hosts_cpu_and_memory(hosted):
    _, page, target = await hosted("local")
    await connect(page, target)
    m = await page.wait("metrics", timeout=40)
    assert m["cpu"]["n"] >= 1 and m["ram"]["total"] > 0 and isinstance(m["gpus"], list)


@pytest.mark.parametrize("bad", ["a b", "x; touch PWNED", "../..", "a" * 33, "a.b"])
async def test_session_name_is_validated(hosted, bad):
    world, page, target = await hosted("local")
    await refused_connect(page, {**target, "session": bad}, "session name")
    assert not world.path("PWNED").exists()


async def test_kernel_death_is_detected_and_restart_recovers(hosted):
    world, page, target = await hosted("local")
    await connect(page, target)
    await run(page, "x = 1")
    subprocess.run(
        ["tmux", "kill-session", "-t", f"=skyde-{target['session']}"],
        check=True,
        env=world.env,
    )
    await page.wait("state", kernel="dead", timeout=60)
    assert "responding" in (await page.wait("error", op=None))["msg"]
    await page.op(op="execute", cell="z", code="1")
    assert "died" in (await page.wait("error", op="execute"))["msg"]
    await page.op(op="restart")
    await page.wait("state", kernel="starting")
    await page.wait("state", kernel="idle", timeout=40)
    assert (await run(page, "2 + 2"))[0][0]["content"]["data"]["text/plain"] == "4"


async def test_a_page_that_connects_is_told_which_cells_are_running(hosting):
    _, page, target, _ = await hosting.start("local")
    await connect(page, target)
    await page.op(op="execute", cell="slow", code="import time\ntime.sleep(3)")
    second = await hosting.last_host.socket(role="editor")
    assert second.events[0]["pending"] == ["slow"]
    await page.wait("done", cell="slow", timeout=15)
    third = await hosting.last_host.socket(role="editor")
    assert third.events[0]["pending"] == []


@pytest.mark.parametrize("kind", KINDS)
async def test_a_python_without_ipykernel_is_refused_with_pythons_own_error(hosted, kind):
    # a Python whose site-packages are off (-S): ipykernel cannot be imported, as with a package
    # installed where that Python does not look
    world, page, target = await hosted(kind)
    python = executable(
        world.path("python-no-site"), f'#!/bin/sh\nexec {shlex.quote(sys.executable)} -S "$@"\n'
    )
    event = await refused_connect(
        page, {**target, "python": str(python)}, f"ipykernel is not importable with {python}"
    )
    assert "No module named 'ipykernel'" in event["msg"]


@pytest.mark.parametrize("kind", KINDS)
async def test_a_python_given_from_the_home_folder_is_found(hosted, kind):
    world, page, target = await hosted(kind)
    executable(
        world.path("env/bin/python"), f'#!/bin/sh\nexec {shlex.quote(sys.executable)} "$@"\n'
    )
    await page.op(op="connect", target={**target, "python": "~/env/bin/python"})
    await page.wait("state", conn="connected", timeout=40)


async def test_a_failed_restart_leaves_the_kernel_none_and_says_why(hosted):
    world, page, target = await hosted("local")
    python = executable(world.path("pw"), f'#!/bin/sh\nexec {shlex.quote(sys.executable)} "$@"\n')
    await connect(page, {**target, "python": str(python)})
    executable(python, "#!/bin/sh\nexit 1\n")  # the host's Python stops working
    await page.op(op="restart")
    state = await page.wait("state", kernel="none", timeout=40)  # set before the refusal is sent
    assert state["detail"]
    assert (await page.wait("error", op="restart"))["msg"]
