"""The deck's runtime settings reach the kernel.

Terminal needs a connection, the env file is read by the kernel and never sent as an event.
"""

import json
import os
import subprocess
import sys
from pathlib import Path

import pytest
from hosthelp import connect, fetch, run, until

KINDS = ["local", "ssh"]

SECRET = "s3cr3t-value-7731"


def tmux(world, *args):
    """Run tmux against the world's own server."""
    return subprocess.run(["tmux", *args], capture_output=True, text=True, env=world.env)


async def terminal_says(page, needle):
    """Wait until the terminal output the page received contains `needle`."""
    while needle not in "".join(e["data"] for e in page.events if e["ev"] == "term_output"):
        await page.wait("term_output", timeout=20)


async def open_terminal(page):
    """Open the terminal and wait for the shell's first screen: input sent earlier is lost."""
    await page.op(op="term_open", cols=80, rows=24)
    await page.wait("term_output", timeout=20)


def exits(page):
    """How many `term_exit` events the page has received."""
    return sum(e["ev"] == "term_exit" for e in page.events)


def venv(path, ipykernel=False):
    """Make a virtual environment at `path`, with an empty `ipykernel` package when asked."""
    subprocess.run(
        [sys.executable, "-m", "venv", "--without-pip", str(path)], check=True, capture_output=True
    )
    if ipykernel:
        site = next(path.glob("lib/python*/site-packages"))
        (site / "ipykernel").mkdir()
        (site / "ipykernel" / "__init__.py").write_text("")


@pytest.mark.parametrize("kind", KINDS)
async def test_env_file_reaches_the_kernel_and_no_event(hosted, kind):
    world, page, target = await hosted(kind)
    world.plant(
        "proj/.env",
        f'# comment\n\nexport SKYDE_P12_SECRET="{SECRET}"\nSKYDE_P12_PLAIN = plain \nnot a pair\n',
    )
    state = await connect(page, {**target, "cwd": "proj", "env_file": ".env"})
    assert state["detail"] == ""
    out, done = await run(
        page, "import os\nos.environ['SKYDE_P12_SECRET'] + '|' + os.environ['SKYDE_P12_PLAIN']"
    )
    # the kernel has them, the history is untouched, and nothing the page receives carries a value
    assert out[0]["content"]["data"]["text/plain"] == repr(f"{SECRET}|plain")
    assert done["count"] == 1
    assert SECRET not in json.dumps([e for e in page.events if e["ev"] != "output"])


@pytest.mark.parametrize("kind", KINDS)
async def test_missing_env_file_is_a_status_warning_not_a_failure(hosted, kind):
    _, page, target = await hosted(kind)
    state = await connect(page, {**target, "env_file": "nope.env"})
    assert "env_file not found on the host: nope.env" in state["detail"]
    assert (await run(page, "1 + 1"))[1]["status"] == "ok"


@pytest.mark.parametrize("kind", KINDS)
async def test_input_typed_before_the_terminals_first_output_reaches_the_shell(hosted, kind):
    _, page, target = await hosted(kind)
    await connect(page, target)
    await page.op(op="term_open", cols=80, rows=24)
    await page.op(op="term_input", data="echo early$((20+22))x\n")  # no wait for the first screen
    await terminal_says(page, "early42x")


@pytest.mark.parametrize("kind", KINDS)
async def test_a_disconnect_ends_the_open_terminal_with_term_exit(hosted, kind):
    _, page, target = await hosted(kind)
    await connect(page, target)
    await open_terminal(page)
    await page.op(op="disconnect")
    await page.wait("state", conn="disconnected")
    await until(lambda: exits(page) == 1, 10)  # the term_exit may come before the state


@pytest.mark.parametrize("kind", KINDS)
async def test_terminal_round_trip_resize_reopen_and_exit(hosted, kind):
    world, page, target = await hosted(kind)
    await connect(page, target)
    session = f"=skyde-{target['session']}"
    await open_terminal(page)
    await page.op(op="term_input", data="echo skyde$((20+22))ok\n")
    await terminal_says(page, "skyde42ok")
    await page.op(op="term_resize", cols=100, rows=30)
    await page.op(op="term_input", data="echo done$((1+1))\n")
    await terminal_says(page, "done2")
    clients = ["list-clients", "-t", session, "-F", "#{client_width}x#{client_height}"]
    assert tmux(world, *clients).stdout.strip() == "100x30"
    await page.op(op="term_open", cols=80, rows=24)  # reopening replaces the first attach
    await page.wait("term_exit")
    assert exits(page) == 1
    await page.wait("term_output", timeout=20)  # the new attach is up: input before is lost
    await page.op(op="term_input", data="echo again$((2+2))\n")
    await terminal_says(page, "again4")
    tmux(world, "detach-client", "-s", session)  # the attach process ends by itself: term_exit
    await page.wait("term_exit")
    assert exits(page) == 2
    await page.op(op="disconnect")  # the kernel and the tmux shell outlive the connection
    await page.wait("state", conn="disconnected")
    assert "shell" in tmux(world, "list-windows", "-t", session, "-F", "#W").stdout.split()
    dead = tmux(world, "list-panes", "-t", f"{session}:shell", "-F", "#{pane_dead}")
    assert dead.stdout.strip() == "0"


async def test_a_terminal_cannot_open_without_a_connection(hosted):
    _, page, _ = await hosted("local")
    await page.op(op="term_open", cols=80, rows=24)
    assert "not connected" in (await page.wait("error", op="term_open"))["msg"]


@pytest.mark.parametrize("kind", KINDS)
async def test_media_from_outputs_dir(hosting, kind):
    world, page, target, _ = await hosting.start(kind)
    await connect(page, target)
    out, _ = await run(page, "import os\nprint(os.environ['SKYDE_OUTPUTS'])")
    folder = out[0]["content"]["text"].strip()
    assert folder.endswith(f".skyde/{target['session']}/outputs") and os.path.isdir(folder)
    await run(
        page,
        """import os
d = os.environ['SKYDE_OUTPUTS']
open(d + '/notes.txt', 'w').write('x')                       # extension not allowed
with open(d + '/huge.png', 'wb') as f: f.truncate(201 << 20)   # over the 200 MB cap
open(d + '/fig one.png', 'wb').write(b'\\x89PNG-data')
open(d + '/clip.webm', 'wb').write(b'webm')
""",
    )
    announced = {}
    while len(announced) < 2:  # the two files may be announced in either order
        event = await page.wait("media", timeout=20)
        announced[event["name"]] = event
    ev = announced["fig one.png"]
    assert announced["clip.webm"]["kind"] == "video"
    session = target["session"]
    assert ev["kind"] == "image" and ev["size"] == 9
    assert ev["url"] == f"/media/{session}/fig%20one.png?v={ev['mtime']}"
    assert await fetch(hosting.last_host, f"/media/{session}/fig%20one.png") == (
        200,
        b"\x89PNG-data",
    )
    assert {e["name"] for e in page.events if e["ev"] == "media"} == {"fig one.png", "clip.webm"}
    late = await hosting.last_host.socket(role="editor")  # a page that connects later is told
    assert {m["name"] for m in late.events[0]["media"]} == {"fig one.png", "clip.webm"}
    await run(
        page,
        "open(__import__('os').environ['SKYDE_OUTPUTS'] + '/fig one.png', 'wb')"
        ".write(b'newer-data')",
    )
    await page.wait("media", name="fig one.png", timeout=20)
    status, body = await fetch(hosting.last_host, f"/media/{session}/fig%20one.png")
    assert (status, body) == (200, b"newer-data")


async def test_outputs_option_overrides_default(hosted):
    world, page, target = await hosted("local")
    custom = world.path("custom out")
    await connect(page, {**target, "outputs": str(custom)})
    out, _ = await run(page, "import os\nprint(os.environ['SKYDE_OUTPUTS'])")
    assert os.path.realpath(out[0]["content"]["text"].strip()) == os.path.realpath(custom)


@pytest.mark.parametrize("kind", KINDS)
async def test_timeout_interrupts_and_reports(hosted, kind):
    _, page, target = await hosted(kind)
    await connect(page, target)
    await page.op(op="execute", cell="slow", code="import time\ntime.sleep(30)", timeout=1)
    done = await page.wait("done", cell="slow", timeout=15)
    assert done["status"] == "timeout" and done["ms"] < 10000
    await page.op(op="execute", cell="fast", code="1+1", timeout=30)  # in time: untouched
    assert (await page.wait("done", cell="fast", timeout=40))["status"] == "ok"
    await page.wait("state", kernel="idle")


@pytest.mark.parametrize("kind", KINDS)
async def test_list_pythons_before_and_after_connect(hosted, kind):
    world, page, target = await hosted(kind)
    home = Path(world.home)
    venv(home / "miniconda3/envs/ml", ipykernel=True)
    venv(home / ".venvs/plain")
    where = {"kind": kind, "host": target["host"]}
    await page.op(op="list_pythons", target=where)  # not connected: a temporary transport
    first = await page.wait("pythons")
    by = {i["path"]: i for i in first["items"]}
    ml, plain = by[f"{home}/miniconda3/envs/ml/bin/python"], by[f"{home}/.venvs/plain/bin/python"]
    assert first["host"] == target["host"]
    assert ml["ipykernel"] is True and plain["ipykernel"] is False
    assert ml["label"] == "conda ml" and plain["label"] == "venv plain"
    assert all(i["version"].count(".") >= 1 for i in first["items"])
    assert len({i["path"] for i in first["items"]}) == len(first["items"])
    await connect(page, target)
    await page.op(op="list_pythons", target=where)  # connected host: the same transport
    assert (await page.wait("pythons"))["items"] == first["items"]


@pytest.mark.parametrize("kind", KINDS)
async def test_setup_is_silent_and_failures_are_errors(hosted, kind):
    _, page, target = await hosted(kind)
    await connect(page, target)
    n = len(page.events)
    await page.op(op="setup", code="print('quiet')\nsetup_value = 5")
    out, done = await run(page, "setup_value")
    assert out[0]["content"]["data"]["text/plain"] == "5" and done["count"] == 1
    assert [e["ev"] for e in page.events[n:] if e["ev"] in ("output", "done")] == ["output", "done"]
    await page.op(op="setup", code="1/0")
    assert "ZeroDivisionError" in (await page.wait("error", op="setup"))["msg"]
