"""The plugin host in the page.

View tabs, a ribbon and panes that follow the active view, plugin documents (undo, save), the error
boundary, page tools over MCP and `open_view`.
"""

import json
import pathlib
import shutil
import urllib.error
import urllib.request

import pytest
from helpers import VIEW, open_rig_page, until

from tests.harness.rig import Rig

ROOT = pathlib.Path(__file__).resolve().parents[2]
GRAPH = ROOT / "examples" / "demo.graph.json"
STRIP = "#ed-tabs [role=tab]"
GRAPH_TAB = "#rtabs [role=tab][data-tab=graph-graph]"
HOME_TAB = "#rtabs [role=tab][data-tab=slides-home]"
INSPECTOR = "[data-pane='graph.inspector']"
NODES = ".plugin-tab:not([hidden]) .node"


# the Deck tab: the home view of the slides plugin
DECK_TAB = "#ed-tabs [data-view='slides.edit']"


def mcp(rig, name, arguments):
    """One authenticated tools/call of the host's MCP endpoint; the decoded JSON-RPC reply."""
    body = {
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {"name": name, "arguments": arguments},
    }
    request = urllib.request.Request(
        f"http://127.0.0.1:{rig.port}/mcp",
        data=json.dumps(body).encode(),
        headers={"Authorization": f"Bearer {rig.token}", "Content-Type": "application/json"},
    )
    with urllib.request.urlopen(request, timeout=30) as reply:
        return json.load(reply)


@pytest.fixture
def platform(browser, world, tmp_path):
    """(page, workspace folder, rig): the host with the graph and boom plugins.

    The new workspace holds two graph files, a code file and a file the boom plugin claims.
    """
    plugins = tmp_path / "plugins"
    shutil.copytree(ROOT / "plugins" / "graph", plugins / "graph")
    shutil.copytree(ROOT / "plugins" / "slides", plugins / "slides")  # the deck routes ask it
    shutil.copytree(ROOT / "tests" / "fixtures" / "plugins" / "boom", plugins / "boom")
    rig = Rig(world, plugins=plugins)
    try:
        folder = pathlib.Path(rig.workspace())
        for name in ("a.graph.json", "b.graph.json"):
            shutil.copy(GRAPH, folder / name)
        (folder / "notes.py").write_text("x = 1\n")
        (folder / "x.boom").write_text("anything\n")
        page = browser.new_page(**VIEW)
        page.errors = []
        page.on("pageerror", lambda e: page.errors.append(str(e)))
        open_rig_page(page, rig)
        page.wait_for_selector(".slide")
        yield page, folder, rig
        page.close()
        assert page.errors == []
    finally:
        rig.close()


def open_file(page, name):
    """Click `name` in the Explorer's workspace root."""
    if page.is_hidden("#ftree"):
        page.click("#ibar [data-view=explorer]")
    page.wait_for_selector("#ftree .kids[data-root=workspace] .ff")
    page.click(f"#ftree .kids[data-root=workspace] .ff:text-is('{name}')")


def control(name):
    """The Graph ribbon tab's button called `name` (the slide tabs have Delete too)."""
    return f"[data-panel=graph-graph] button:text-is('{name}')"


def tabs(page):
    return page.locator(STRIP).all_inner_texts()


def selected(page):
    return page.inner_text(f"{STRIP}[aria-selected=true]")


def test_the_deck_and_two_graphs_and_a_code_file_share_one_strip_and_the_ribbon_follows(platform):
    page, _folder, _rig = platform
    # a tab joins the strip when its file's read answers, so each open waits for its tab
    for name in ("a.graph.json", "b.graph.json", "notes.py"):
        open_file(page, name)
        until(lambda name=name: tabs(page)[-1] == name)
    assert tabs(page) == ["Deck", "a.graph.json", "b.graph.json", "notes.py"]
    # a code file shows the host tabs only
    until(lambda: page.is_hidden(HOME_TAB) and page.is_hidden(GRAPH_TAB))
    assert page.is_visible("#tab-view") and page.is_visible("#tab-code")
    page.click(f"{STRIP}:text-is('a.graph.json')")
    until(
        lambda: (
            page.is_visible(GRAPH_TAB) and page.get_attribute(GRAPH_TAB, "aria-selected") == "true"
        )
    )
    assert page.is_hidden(HOME_TAB) and page.is_hidden("#tab-slides-insert")
    assert page.locator(NODES).count() == 3
    page.click(f"{STRIP}:text-is('b.graph.json')")
    until(lambda: selected(page) == "b.graph.json")
    page.click(DECK_TAB)
    until(lambda: page.is_visible(HOME_TAB) and page.is_hidden(GRAPH_TAB))
    assert page.get_attribute(HOME_TAB, "aria-selected") == "true"
    assert page.is_visible("#stage") and page.is_hidden("#view-area")


DECK_QUICK_ACCESS = ("#present", "#file", "#autosave", "#pos")


def test_the_deck_quick_access_items_show_only_while_the_deck_tab_is_active(platform):
    page, _folder, _rig = platform
    assert all(page.is_visible(item) for item in DECK_QUICK_ACCESS)
    open_file(page, "a.graph.json")
    until(lambda: selected(page) == "a.graph.json")
    until(lambda: all(page.is_hidden(item) for item in DECK_QUICK_ACCESS))
    open_file(page, "notes.py")
    until(lambda: selected(page) == "notes.py")
    assert all(page.is_hidden(item) for item in DECK_QUICK_ACCESS)
    page.click(DECK_TAB)
    until(lambda: all(page.is_visible(item) for item in DECK_QUICK_ACCESS))
    assert page.is_visible("#save-btn") and page.is_visible("#undo-btn")


def test_a_graph_edit_is_one_undo_step_and_the_save_reaches_the_file(platform):
    page, folder, _rig = platform
    open_file(page, "a.graph.json")
    page.wait_for_selector(NODES)
    page.click(control("Add node"))
    until(lambda: page.locator(NODES).count() == 4)
    assert "dirty" in page.get_attribute(f"{STRIP}[aria-selected=true]", "class")
    page.click("#undo-btn")
    until(lambda: page.locator(NODES).count() == 3)
    assert "dirty" not in page.get_attribute(f"{STRIP}[aria-selected=true]", "class")
    page.click("#redo-btn")
    until(lambda: page.locator(NODES).count() == 4)
    page.click("#save-btn")
    until(lambda: len(json.loads((folder / "a.graph.json").read_text())["nodes"]) == 4)
    # the file is on disk before `file_saved` reaches the page, which then clears the dirty mark
    until(lambda: "dirty" not in page.get_attribute(f"{STRIP}[aria-selected=true]", "class"))
    assert len(json.loads((folder / "b.graph.json").read_text())["nodes"]) == 3


def test_the_inspector_and_delete_follow_the_selection_and_the_toggle_its_value(platform):
    page, _folder, _rig = platform
    open_file(page, "a.graph.json")
    page.wait_for_selector(NODES)
    assert page.is_hidden(INSPECTOR) and page.is_disabled(control("Delete"))
    page.click(".plugin-tab:not([hidden]) .node[data-id=n2]")
    page.wait_for_selector(f"{INSPECTOR} input[aria-label=factor]")
    assert page.is_enabled(control("Delete"))
    page.fill(f"{INSPECTOR} input[aria-label=factor]", "3")
    page.keyboard.press("Enter")
    until(lambda: "dirty" in page.get_attribute(f"{STRIP}[aria-selected=true]", "class"))
    page.click("#undo-btn")
    until(lambda: page.input_value(f"{INSPECTOR} input[aria-label=factor]") == "0.5")
    pressed = control("Snap to grid")
    assert page.get_attribute(pressed, "aria-pressed") == "false"
    page.click(pressed)
    until(lambda: page.get_attribute(pressed, "aria-pressed") == "true")
    page.click(control("Delete"))
    until(lambda: page.locator(NODES).count() == 2)
    assert page.is_hidden(INSPECTOR)
    # switching to the deck clears the selection the pane depends on
    page.click(".plugin-tab:not([hidden]) .node[data-id=n1]")
    page.wait_for_selector(INSPECTOR)
    page.click(DECK_TAB)
    until(lambda: page.is_hidden(INSPECTOR))


def test_a_plugin_whose_mount_throws_shows_a_card_and_the_rest_keeps_working(platform):
    page, _folder, _rig = platform
    open_file(page, "x.boom")
    page.wait_for_selector(".plugin-error")
    card = page.inner_text(".plugin-error")
    assert "Boom" in card and "boom: mount failed" in card
    assert page.get_attribute(".plugin-error", "role") == "alert"
    open_file(page, "a.graph.json")
    until(lambda: page.locator(NODES).count() == 3)
    page.click(f"{STRIP}:text-is('x.boom')")
    until(lambda: page.is_visible(".plugin-error"))
    page.click(DECK_TAB)
    assert page.is_visible("#stage")
    page.errors.clear()  # the boundary logs the failure to the console, not as an uncaught error


def test_plugin_css_is_scoped_and_every_box_carries_its_plugin(platform):
    page, _folder, rig = platform
    open_file(page, "a.graph.json")
    page.wait_for_selector(NODES)
    assert (
        page.evaluate("document.querySelector('.plugin-tab .plugin-view').dataset.plugin")
        == "graph"
    )
    assert page.evaluate(
        "[...document.querySelectorAll('style')].some("
        "s => s.textContent.startsWith('@scope ([data-plugin=\"graph\"])'))"
    )
    # outside a graph box the plugin's `.node` rule does not apply
    assert (
        page.evaluate(
            "(() => { const e = document.createElement('div'); e.className = 'node';"
            " document.body.append(e);"
            " const r = getComputedStyle(e).cursor; e.remove(); return r; })()"
        )
        != "pointer"
    )
    base = f"http://127.0.0.1:{rig.port}"
    with urllib.request.urlopen(f"{base}/plugins/graph/page/index.js") as served_file:
        assert served_file.status == 200
    for hidden in ("manifest.json", "page/../manifest.json", "page/nothing.js"):
        with pytest.raises(urllib.error.HTTPError) as refused:
            urllib.request.urlopen(f"{base}/plugins/graph/{hidden}")
        refused.value.close()  # an unclosed error response is a ResourceWarning at collection
        assert refused.value.code == 404


def test_an_agent_reads_and_edits_a_graph_through_the_same_document(platform):
    page, folder, rig = platform
    open_file(page, "a.graph.json")
    page.wait_for_selector(NODES)
    read = json.loads(
        mcp(rig, "graph_read_graph", {"path": "a.graph.json"})["result"]["content"][0]["text"]
    )
    assert [n["id"] for n in read["nodes"]] == ["n1", "n2", "n3"]
    added = json.loads(
        mcp(rig, "graph_add_node", {"path": "a.graph.json", "kind": "gain", "x": 5, "y": 6})[
            "result"
        ]["content"][0]["text"]
    )
    assert added == {"id": "n4"}
    until(lambda: page.locator(NODES).count() == 4)  # the open tab shows it: one model
    until(lambda: len(json.loads((folder / "a.graph.json").read_text())["nodes"]) == 4)
    page.click("#undo-btn")  # one undo step takes it back
    until(lambda: page.locator(NODES).count() == 3)
    refused = mcp(rig, "graph_add_node", {"path": "a.graph.json", "kind": "fft"})["result"]
    assert refused["isError"] and "unknown node kind" in refused["content"][0]["text"]


def test_open_view_opens_a_graph_tab_or_a_code_tab(platform):
    page, _folder, rig = platform
    opened = mcp(rig, "open_view", {"path": "b.graph.json"})["result"]
    assert not opened.get("isError")
    until(lambda: tabs(page) == ["Deck", "b.graph.json"] and page.locator(NODES).count() == 3)
    mcp(rig, "open_view", {"path": "notes.py"})
    until(lambda: tabs(page) == ["Deck", "b.graph.json", "notes.py"])
    missing = mcp(rig, "open_view", {"path": "nothing.graph.json"})["result"]
    assert missing["isError"]


def test_a_graph_file_in_another_format_is_refused_by_name(platform):
    page, folder, _rig = platform
    (folder / "old.graph.json").write_text(
        '{"format": "mv-graph", "version": 2, "nodes": [], "edges": []}'
    )
    open_file(page, "old.graph.json")
    page.wait_for_selector("#toast.on")
    assert "unsupported mv-graph version 2" in page.inner_text("#toast")
    assert tabs(page) == ["Deck"] or page.is_hidden("#ed-tabs")


# hold back the host's answer to the read of a.graph.json by one second
SLOW_READ = """
const Socket = window.WebSocket;
window.WebSocket = class extends Socket {
  set onmessage(fn) {
    super.onmessage = (m) =>
      /"ev":\\s*"file"/.test(m.data) && m.data.includes("a.graph.json")
        ? setTimeout(() => fn(m), 1000)
        : fn(m);
  }
};
"""


def test_tabs_join_the_strip_in_the_order_they_were_opened_and_a_failed_read_leaves_none(
    platform,
):
    page, _folder, rig = platform
    page.add_init_script(SLOW_READ)
    page.reload()
    page.wait_for_selector(".slide")
    open_file(page, "a.graph.json")
    open_file(page, "b.graph.json")  # its read answers first
    until(lambda: len(tabs(page)) == 3)
    assert tabs(page) == ["Deck", "a.graph.json", "b.graph.json"]
    reply = mcp(rig, "open_view", {"path": "gone.graph.json"})
    assert reply["result"]["isError"]
    open_file(page, "notes.py")
    until(lambda: len(tabs(page)) == 4)
    assert tabs(page) == ["Deck", "a.graph.json", "b.graph.json", "notes.py"]
