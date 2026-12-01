"""Lint and format of Python text on both roots: with ruff on the host, and without it."""

import os
import shutil
import sys

import pytest

BROKEN = "def f(:\n    pass\n"
UNUSED = "import os\n"
WITH_RUFF = {
    "PATH": f"{os.path.dirname(sys.executable)}:/usr/bin:/bin"
}  # the dev environment's bin
UGLY = "x   =   {'a':1}\n"
BEAUTIFUL = 'x = {"a": 1}\n'


async def lint(page, text, path="a.py", **fields):
    """Ask for the lint of `text` as workspace file `path`; the `lint` event that answers."""
    await page.op(op="lint_file", root="workspace", path=path, text=text, **fields)
    return await page.wait("lint")


async def format_text(page, text, path="a.py", **fields):
    """Ask for `text` formatted as workspace file `path`; the `formatted` event that answers."""
    await page.op(op="format_file", root="workspace", path=path, text=text, **fields)
    return await page.wait("formatted")


@pytest.fixture
def without_ruff(tmp_path):
    """The environment of a host with Python and no ruff: one folder holding a python3 link."""
    bare = tmp_path / "bare"
    bare.mkdir()
    (bare / "python3").symlink_to(shutil.which("python3", path=os.path.dirname(sys.executable)))
    assert not shutil.which("ruff", path=f"{bare}:/usr/bin:/bin")
    return {"PATH": f"{bare}:/usr/bin:/bin"}


async def test_ruff_reports_a_syntax_error_and_a_rule_finding_with_positions(workspace_hosted):
    _, page, _, _ = await workspace_hosted(env=WITH_RUFF)
    broken = await lint(page, BROKEN, tag="t")
    assert (broken["tool"], broken["ruff"], broken["tag"]) == ("ruff", True, "t")
    assert broken["diagnostics"][0]["line"] == 1 and broken["diagnostics"][0]["message"]
    (finding,) = (await lint(page, UNUSED))["diagnostics"]
    assert (finding["code"], finding["line"], finding["col"]) == ("F401", 1, 8)
    assert (await lint(page, "x = 1\n"))["diagnostics"] == []


async def test_without_ruff_python_checks_the_syntax_and_says_so(workspace_hosted, without_ruff):
    _, page, _, _ = await workspace_hosted(env=without_ruff)
    event = await lint(page, BROKEN)
    assert (event["tool"], event["ruff"]) == ("syntax", False)
    (finding,) = event["diagnostics"]
    assert finding["line"] == 1 and finding["code"] is None and finding["message"]
    assert (await lint(page, UNUSED))["diagnostics"] == []  # the syntax check has no rules


async def test_format_rewrites_the_text_with_ruff_and_refuses_without_it(workspace_hosted):
    _, page, _, _ = await workspace_hosted(env=WITH_RUFF)
    formatted = await format_text(page, UGLY, tag="f")
    assert formatted["text"] == BEAUTIFUL and formatted["tag"] == "f"
    await page.op(op="format_file", root="workspace", path="a.py", text=BROKEN)
    assert "could not format a.py" in (await page.wait("error", op="format_file"))["msg"]
    # a host with Python and no ruff
    _, bare_page, _, _ = await workspace_hosted(env={"PATH": "/usr/bin:/bin"})
    await bare_page.op(op="format_file", root="workspace", path="a.py", text=UGLY)
    refusal = await bare_page.wait("error", op="format_file")
    assert "ruff is not installed on the host" in refusal["msg"]


@pytest.mark.parametrize("op", ["lint_file", "format_file"])
async def test_a_file_that_is_not_python_or_lies_outside_the_workspace_is_refused(
    workspace_hosted, op
):
    _, page, _, _ = await workspace_hosted(env=WITH_RUFF)
    await page.op(op=op, root="workspace", path="notes.md", text="# x\n")
    assert "notes.md: not a Python file" in (await page.wait("error", op=op))["msg"]
    await page.op(op=op, root="workspace", path="../x.py", text="x = 1\n")
    assert "outside the workspace folder" in (await page.wait("error", op=op))["msg"]
    assert not [e for e in page.events if e["ev"] in ("lint", "formatted")]


async def test_the_target_root_runs_on_its_host_in_its_folder(hosting):
    host_path = f"{os.path.dirname(sys.executable)}:/usr/bin:/bin"
    world, page, target, _ = await hosting.start("local", env={"PATH": host_path})
    world.plant("proj/ruff.toml", '[format]\nquote-style = "single"\n')
    at_proj = {**target, "cwd": str(world.path("proj"))}
    await page.op(op="format_file", root="target", target=at_proj, path="a.py", text=UGLY)
    # the host folder's own ruff configuration
    assert (await page.wait("formatted"))["text"] == "x = {'a': 1}\n"
    gone = {**target, "cwd": str(world.path("gone"))}
    await page.op(op="lint_file", root="target", target=gone, path="a.py", text="x = 1\n")
    assert "folder not found on the host" in (await page.wait("error", op="lint_file"))["msg"]
