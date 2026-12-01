"""A file the Explorer shows opens in its kind's view from either root, local or over SSH.

The oracle is the bytes the host's world holds (the target's folder is the world's home) and the
ops the host received.
"""

import json
import pathlib
import shutil

import pytest
from helpers import LOCAL, VIEW, open_rig_page, put, until

from tests.harness.rig import Rig

ROOT = pathlib.Path(__file__).resolve().parents[2]
GRAPH = (ROOT / "examples" / "demo.graph.json").read_text()
STRIP = "#ed-tabs [role=tab]"
NODES = ".plugin-tab:not([hidden]) .node"
TARGET_FILES = "#ftree .kids[data-root=target] .ff"


@pytest.fixture(params=["local", "ssh"])
def target_page(request, browser, world, tmp_path):
    """(page, rig, target): a workspace page with the graph plugin, connected to a target.

    The target's folder is the world's home, which holds demo.graph.json and talk.md.
    """
    plugins = tmp_path / "plugins"
    shutil.copytree(ROOT / "plugins" / "graph", plugins / "graph")
    shutil.copytree(ROOT / "plugins" / "slides", plugins / "slides")
    rig = Rig(world, plugins=plugins)
    page = None
    try:
        rig.workspace()
        world.plant("demo.graph.json", GRAPH)
        world.plant("talk.md", "# Deck\n")
        kind = {"kind": "ssh", "host": world.ssh_alias("alpha")} if request.param == "ssh" else {}
        target = {**LOCAL, **kind, "cwd": str(world.home.resolve())}
        page = browser.new_page(**VIEW)
        page.errors = []
        page.on("pageerror", lambda e: page.errors.append(str(e)))
        open_rig_page(page, rig)
        page.wait_for_selector(".slide")
        rig.connect(target)
        page.click("#ibar [data-view=explorer]")
        yield page, rig, target
        assert page.errors == []
    finally:
        if page:
            page.close()
        rig.close()


def open_target_file(page, name):
    page.wait_for_selector(TARGET_FILES)
    page.click(f"{TARGET_FILES}:text-is('{name}')")


def test_a_graph_file_in_the_kernel_folder_opens_in_the_graph_view_and_saves_there(target_page):
    page, rig, target = target_page
    open_target_file(page, "demo.graph.json")
    until(lambda: page.locator(NODES).count() == 3)
    assert page.locator(STRIP).all_inner_texts()[-1] == "demo.graph.json"
    read = next(
        o for o in rig.ops if o["op"] == "read_file" and o["path"].endswith("demo.graph.json")
    )
    assert (read["root"], read["target"]["host"]) == ("target", target["host"])
    page.click(f"{NODES} >> nth=0")
    page.click("[data-panel=graph-graph] button:text-is('Delete')")
    until(lambda: page.locator(NODES).count() == 2)
    page.keyboard.press("ControlOrMeta+S")
    until(lambda: any(o["op"] == "write_file" for o in rig.ops))
    wrote = next(o for o in rig.ops if o["op"] == "write_file")
    assert (wrote["root"], wrote["target"]["host"]) == ("target", target["host"])
    until(lambda: len(json.loads(rig.world.read("demo.graph.json"))["nodes"]) == 2)


def test_a_change_on_disk_reaches_a_target_document(target_page):
    page, rig, _target = target_page
    open_target_file(page, "demo.graph.json")
    until(lambda: page.locator(NODES).count() == 3)
    changed = json.loads(GRAPH)
    changed["nodes"] = changed["nodes"][:1]
    changed["edges"] = []
    put(rig.world.path("demo.graph.json"), json.dumps(changed))
    until(lambda: page.locator(NODES).count() == 1, timeout=15)


def test_a_deck_file_in_the_kernel_folder_opens_as_text(target_page):
    page, _rig, _target = target_page
    open_target_file(page, "talk.md")
    page.wait_for_selector("#editor-area .ed-pane:not([hidden]) .cm-content")
    assert page.locator(STRIP).all_inner_texts()[-1] == "talk.md"
