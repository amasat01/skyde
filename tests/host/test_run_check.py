"""run-check: the cell list matches the page's parser.

It also covers the table and exit code, the saved outputs and the refusal of a document no plugin
reads. The sub-command runs as a process against a planted world.
"""

import json
import subprocess
import sys

import pytest_asyncio

from tests.harness.hostproc import HOST_CMD, ROOT

DECK = """# One
```{code-cell} python
:id: setup
x = 41
```
Some text with a fence:
````python
not a cell
````
```{code-cell} python
print("hi")
x + 1
```

---

```{code-cell} python
:timeout: 1
import time
time.sleep(20)
```
```{code-cell} python
1 / 0
```
"""


class Check:
    """The `run-check` sub-command run against a world, for one target kind."""

    def __init__(self, world, kind):
        """Keep the world and the ssh alias (or `local`) the sub-command is told."""
        self.world = world
        self.target = world.ssh_alias("target") if kind == "ssh" else "local"

    def run(self, deck, save=False):
        """Run `run-check` on `deck`; the completed process (text output)."""
        command = [*HOST_CMD, "run-check", str(deck), "--target", self.target]
        command += ["--python", sys.executable]
        if save:
            command.append("--save")
        return subprocess.run(
            command, cwd=ROOT, env=self.world.env, capture_output=True, text=True, timeout=120
        )


@pytest_asyncio.fixture(params=["local", "ssh"])
async def check(request, tmp_path):
    """A `Check` over a new world."""
    from tests.harness.world import World

    world = World(tmp_path / "world")
    yield Check(world, request.param)
    world.close()


async def test_run_check_table_exit_code_and_no_sidecar_unless_saved(check):
    deck = check.world.plant("d.md", DECK)
    done = check.run(deck)
    lines = done.stdout.splitlines()
    assert done.returncode == 1 and not (deck.parent / "d.md.outputs.json").exists()
    rows = {ln.split()[0]: ln.split()[1] for ln in lines[1:5]}
    assert rows == {"setup": "ok", "c1": "ok", "c2": "timeout", "c3": "error"}
    assert "1/4" not in done.stdout and "2/4 cells ok, 2 failed" in done.stdout
    assert "ZeroDivisionError: division by zero" in done.stdout
    listed = subprocess.run(
        ["tmux", "ls"], capture_output=True, text=True, env=check.world.env
    ).stdout
    assert listed.count("skydecheck") == 0  # the kernel is shut down


async def test_all_ok_exits_0_and_save_writes_the_sidecar(check):
    deck = check.world.plant("ok.md", "```{code-cell} python\n:id: a\nprint('hello')\n```\n")
    done = check.run(deck, save=True)
    assert done.returncode == 0 and done.stdout.splitlines()[-1] == "1/1 cells ok"
    side = json.loads(check.world.read("ok.md.outputs.json"))
    assert side["a"][0]["type"] == "stream" and side["a"][0]["content"]["text"] == "hello\n"
    assert isinstance(side["a"][0]["ts"], int)


async def test_save_writes_a_workspace_deck_outputs_into_dot_skyde(check):
    # a workspace is a folder holding .skyde/workspace.json, its git repository and its deck
    folder = check.world.path("talk")
    for step in (["init", "-q", "--initial-branch=main"],):
        subprocess.run(["git", "-C", str(folder.parent), *step, str(folder)], check=True)
    check.world.plant(
        "talk/.skyde/workspace.json", json.dumps({"format": 1, "id": "w", "open": ["talk.md"]})
    )
    deck = check.world.plant("talk/talk.md", "```{code-cell} python\n:id: a\nprint('hello')\n```\n")
    assert check.run(deck, save=True).returncode == 0
    outputs = json.loads(check.world.read("talk/.skyde/outputs.json"))
    assert outputs["a"][0]["content"]["text"] == "hello\n"
    assert not (folder / "talk.md.outputs.json").exists()


async def test_run_check_of_a_file_no_plugin_owns_says_so_and_fails(check):
    script = check.world.plant("script.py", "1\n")
    done = check.run(script)
    assert done.returncode == 1 and "no plugin reads this kind of file" in done.stdout


def test_cli_exit_code_and_table(tmp_path):
    from tests.harness.world import World

    world = World(tmp_path / "world")
    try:
        text = (
            "```{code-cell} python\n:id: a\n1\n```\n```{code-cell} python\n:id: b\nraise "
            "ValueError('boom')\n```\n"
        )
        deck = world.plant("d.md", text)
        done = subprocess.run(
            [*HOST_CMD, "run-check", str(deck)],
            cwd=ROOT,
            capture_output=True,
            text=True,
            timeout=120,
            env=world.env,
        )
        assert done.returncode == 1 and "ValueError: boom" in done.stdout, done.stdout + done.stderr
        assert "1/2 cells ok, 1 failed" in done.stdout
    finally:
        world.close()
