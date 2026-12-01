"""One kernel per language: separate, lazily started and restartable; set_var never runs as code."""

import json
import subprocess
import sys

import pytest
from hosthelp import connect, run, text

KINDS = ["local", "ssh"]


def kernelspec(world, name, language):
    """Install a fake language kernelspec in the world's home.

    The spec launches ipykernel, so the 'r' kernel is a second, separate python process.
    """
    # the user kernel dir of the host OS
    folder = "Library/Jupyter" if sys.platform == "darwin" else ".local/share/jupyter"
    spec = {
        "argv": [sys.executable, "-m", "ipykernel_launcher", "-f", "{connection_file}"],
        "display_name": name,
        "language": language,
    }
    world.plant(f"{folder}/kernels/{name}/kernel.json", json.dumps(spec))


def kernel_sessions(world):
    """The names of the tmux sessions the world's host has started (one per running kernel)."""
    listed = subprocess.run(
        ["tmux", "ls", "-F", "#S"], capture_output=True, text=True, env=world.env
    ).stdout
    return sorted(listed.split())


async def lang_run(page, cell, code, lang):
    """Execute `code` in `lang`'s kernel as cell `cell`; return `(outputs, done)`."""
    await page.op(op="execute", cell=cell, code=code, lang=lang)
    done = await page.wait("done", cell=cell, timeout=40)
    return [e for e in page.events if e["ev"] == "output" and e["cell"] == cell], done


@pytest.mark.parametrize("kind", KINDS)
async def test_second_language_kernel_is_separate_lazy_and_restartable(hosted, kind):
    world, page, target = await hosted(kind)
    kernelspec(world, "r", "R")
    await connect(page, target)
    assert kernel_sessions(world) == ["skyde-s1"]  # lazy: nothing started yet
    await run(page, "x = 'py'")
    out, done = await lang_run(page, "r1", "y = 'other'\n'y' in globals(), 'x' in globals()", "r")
    assert done["status"] == "ok" and out[0]["content"]["data"]["text/plain"] == "(True, False)"
    assert await text(page, "'y' in globals()") == "False"  # python has its own namespace
    out, _ = await lang_run(page, "r2", "y", "R")  # matched by the spec's language too
    assert out[0]["content"]["data"]["text/plain"] == "'other'"
    assert kernel_sessions(world) == ["skyde-s1", "skyde-s1-r"]  # the same kernel, not a third
    await page.op(op="restart", lang="r")  # only that kernel: python keeps its state
    assert await text(page, "x") == "'py'"
    out, _ = await lang_run(page, "r3", "'y' in globals()", "r")
    assert out[0]["content"]["data"]["text/plain"] == "False"
    code = "import time\nprint('started', flush=True)\ntime.sleep(30)"
    await page.op(op="execute", cell="slow", code=code, lang="r")
    await page.wait("output", cell="slow")
    await page.op(op="interrupt", lang="r")  # acts on the cell's kernel
    assert (await page.wait("done", cell="slow", timeout=15))["status"] == "error"
    await page.op(op="restart")  # all: the language kernels go away, python restarts
    await page.wait("state", kernel="starting")
    await page.wait("state", kernel="idle", timeout=40)
    assert await text(page, "'x' in globals()") == "False"
    assert kernel_sessions(world) == ["skyde-s1"]


async def test_missing_kernelspec_is_a_clear_error(hosted):
    _, page, target = await hosted("local")
    await connect(page, target)
    await page.op(op="execute", cell="j", code="1", lang="julia")
    assert (
        "no kernelspec for 'julia' on the host" in (await page.wait("error", op="execute"))["msg"]
    )
    assert await text(page, "1 + 1") == "2"  # the python kernel is untouched


@pytest.mark.parametrize("kind", KINDS)
async def test_set_var_is_silent_and_never_code(hosted, kind):
    _, page, target = await hosted(kind)
    await connect(page, target)
    n = len(page.events)
    await page.op(op="set_var", name="alpha", value=0.5)
    await page.op(op="set_var", name="mode", value="a'; import os; os.environ['PWNED']='1'; '")
    await page.op(op="set_var", name="on", value=True)
    out, done = await run(page, "import os\n(alpha, mode, on, 'PWNED' in os.environ)")
    assert (
        out[0]["content"]["data"]["text/plain"]
        == "(0.5, \"a'; import os; os.environ['PWNED']='1'; '\", True, False)"
        and done["count"] == 1
    )
    assert [e["ev"] for e in page.events[n:] if e["ev"] in ("output", "done")] == ["output", "done"]
    for name, value in (("1x", 1), ("a b", 1), ("a;b", 1), ("ok", [1]), ("ok", None), (3, 1)):
        await page.op(op="set_var", name=name, value=value)
        await page.wait("error", op="set_var")
