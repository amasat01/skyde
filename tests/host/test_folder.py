"""Tests of the chosen folder.

The kernel and the terminal run from it, and list_dir lists it, on a local and an ssh target.
"""

import os
import subprocess

import pytest
from hosthelp import connect, see, text

KINDS = ["local", "ssh"]


@pytest.mark.parametrize("kind", KINDS)
async def test_cwd_import_reattach_and_state(hosted, kind):
    world, page, target = await hosted(kind)
    home = os.path.realpath(world.home)
    for d, mod in (("proj", "helper"), ("other", "helper2")):
        world.plant(f"{d}/{mod}.py", "VALUE = 7\n")
    await page.op(op="connect", target={**target, "cwd": "~/proj"})
    await page.wait("state", conn="connected", cwd=f"{home}/proj", kernel="idle", timeout=40)
    assert await text(page, "import os; os.getcwd()") == repr(f"{home}/proj")
    assert await text(page, "import helper; helper.VALUE") == "7"
    # reattach: the running kernel follows the new folder
    await page.op(op="connect", target={**target, "cwd": "other"})
    await page.wait("state", conn="connected", cwd=f"{home}/other", kernel="idle", timeout=40)
    assert await text(page, "import os; os.getcwd()") == repr(f"{home}/other")
    assert await text(page, "import helper2; helper2.VALUE") == "7"
    await page.op(op="restart")  # a fresh kernel starts in the folder too
    await page.wait("state", kernel="starting")
    await page.wait("state", kernel="idle", timeout=40)
    assert await text(page, "import os; os.getcwd()") == repr(f"{home}/other")
    await page.op(op="connect", target=target)  # no cwd: the host's home
    await page.wait("state", conn="connected", cwd=home, kernel="idle", timeout=40)
    assert await text(page, "import os; os.getcwd()") == repr(home)
    await page.op(op="disconnect")
    await page.wait("state", conn="disconnected", cwd=None)


@pytest.mark.parametrize("kind", KINDS)
async def test_missing_folder_fails_the_connect(hosted, kind):
    _, page, target = await hosted(kind)
    await page.op(op="connect", target={**target, "cwd": "nope/deeper"})
    refusal = await page.wait("error", op="connect", timeout=40)
    assert "folder not found on the host: nope/deeper" in refusal["msg"]
    assert not [e for e in page.events if e["ev"] == "state" and e["conn"] == "connected"]


@pytest.mark.parametrize("kind", KINDS)
async def test_terminal_window_starts_in_the_folder(hosted, kind):
    world, page, target = await hosted(kind)
    home = os.path.realpath(world.home)
    os.makedirs(f"{home}/proj")
    await page.op(op="connect", target={**target, "cwd": "proj"})
    await page.wait("state", conn="connected", kernel="idle", timeout=40)
    await page.op(op="term_open", cols=80, rows=24)
    await page.wait("term_output", timeout=20)  # attached: the shell's first screen
    await page.op(op="term_input", data="echo up$((1+1))\n")
    await see(page, "up2")
    path = subprocess.run(
        [
            "tmux",
            "display",
            "-p",
            "-t",
            f"=skyde-{target['session']}:shell",
            "#{pane_current_path}",
        ],
        capture_output=True,
        text=True,
        env=world.env,
    ).stdout.strip()
    assert os.path.realpath(path) == f"{home}/proj"


@pytest.mark.parametrize("kind", KINDS)
async def test_list_dir_order_hidden_cap_and_errors(hosted, kind):
    world, page, target = await hosted(kind)
    home = os.path.realpath(world.home)
    d = f"{home}/tree"
    for sub in ("zeta", "Alpha", ".git"):
        os.makedirs(f"{d}/{sub}")
    for n in ("b.py", "a.txt", ".hidden", "C.py"):
        world.plant(f"tree/{n}", "")
    where = {"kind": kind, "host": target["host"]}
    # not connected: a temporary transport
    await page.op(op="list_dir", target=where, path="~/tree", tag="t")
    ev = await page.wait("dir", tag="t")
    assert (ev["host"], ev["path"], ev["parent"], ev["truncated"]) == (
        target["host"],
        d,
        home,
        False,
    )
    assert [(e["name"], e["dir"]) for e in ev["entries"]] == [
        ("Alpha", True),
        ("zeta", True),
        ("a.txt", False),
        ("b.py", False),
        ("C.py", False),
    ]
    os.makedirs(f"{home}/big")
    for i in range(520):
        world.plant(f"big/f{i:03}", "")
    await connect(page, target)  # connected host: the same transport
    await page.op(op="list_dir", target=where, path="big", tag="big")
    big = await page.wait("dir", tag="big")
    assert len(big["entries"]) == 500 and big["truncated"] is True
    assert big["entries"][0]["name"] == "f000"
    await page.op(op="list_dir", target=where, path="missing")
    missing = await page.wait("error", op="list_dir")
    assert "folder not found on the host: missing" in missing["msg"]


async def test_local_default_cwd_is_the_deck_folder(hosting):
    world, page, target, _ = await hosting.start("local", deck="talk/deck.md")
    world.plant("talk/helper.py", "VALUE = 3\n")
    deck_folder = os.path.realpath(world.path("talk"))
    await page.op(op="list_dir", target={"kind": "local", "host": ""})  # no path: the deck folder
    listing = await page.wait("dir")
    assert listing["path"] == deck_folder
    assert {"name": "helper.py", "dir": False} in listing["entries"]
    await page.op(op="connect", target=target)
    assert (await page.wait("state", kernel="idle", timeout=40))["cwd"] == deck_folder
    code = "import os, helper; os.getcwd() + str(helper.VALUE)"
    assert await text(page, code) == repr(deck_folder + "3")
