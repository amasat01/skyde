"""A kernel's Python given as an environment's top folder, and the terminal in that environment."""

import sys
from pathlib import Path

import pytest
from hosthelp import connect, run

KINDS = ["local", "ssh"]
# the test's own virtual environment: its top folder holds pyvenv.cfg and bin/python. The PATH
# the shell starts with is pinned by the unit tests of the terminal: a shell's start-up files may
# reorder it, so only VIRTUAL_ENV is looked at in the running terminal.
ENVIRONMENT = Path(sys.executable).parent.parent


async def terminal_says(page, needle):
    """Wait until the terminal output the page received contains `needle`."""
    while needle not in "".join(e["data"] for e in page.events if e["ev"] == "term_output"):
        await page.wait("term_output", timeout=20)


@pytest.mark.parametrize("kind", KINDS)
async def test_an_environment_folder_runs_the_kernel_with_the_interpreter_inside(hosted, kind):
    _, page, target = await hosted(kind)
    await connect(page, {**target, "python": str(ENVIRONMENT)})
    out, done = await run(page, "import sys\nsys.prefix")
    assert done["status"] == "ok"
    assert out[0]["content"]["data"]["text/plain"] == repr(str(ENVIRONMENT))


@pytest.mark.parametrize("kind", KINDS)
async def test_a_folder_with_no_interpreter_is_refused_by_name(hosted, kind):
    world, page, target = await hosted(kind)
    empty = world.path("empty-env")
    empty.mkdir()
    await page.op(op="connect", target={**target, "python": str(empty)})
    state = await page.wait("state", conn="disconnected")
    assert f"{empty} is a folder with no Python in it" in state["detail"]
    assert "bin/python3, bin/python, Scripts/python.exe" in state["detail"]


@pytest.mark.parametrize("kind", KINDS)
async def test_the_terminal_starts_in_the_kernels_environment(hosted, kind):
    _, page, target = await hosted(kind)
    await connect(page, {**target, "python": str(ENVIRONMENT)})
    await page.op(op="term_open", cols=120, rows=24)
    await page.wait("term_output", timeout=20)  # the shell's first screen: earlier input is lost
    await page.op(op="term_input", data='echo "ve=$VIRTUAL_ENV"\n')
    await terminal_says(page, f"ve={ENVIRONMENT}")
