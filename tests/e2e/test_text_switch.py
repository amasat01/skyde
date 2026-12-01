"""Option+Cmd+U and the strip's end button switch a view and the text of the same file.

The oracles are the tab in front and its content as the page shows it.
"""

import json
import pathlib

from helpers import EDITOR_DECK, VIEW, B, centre, near, put, ready, style, until

GRAPH = (pathlib.Path(__file__).resolve().parents[2] / "examples" / "demo.graph.json").read_text()
NODES = ".plugin-tab:not([hidden]) .node"
TWO_NODES = json.dumps(
    {
        "format": "mv-graph",
        "version": 1,
        "nodes": [
            {"id": "n1", "kind": "sine", "x": 40, "y": 40, "params": {"freq": 2}},
            {"id": "n2", "kind": "gain", "x": 240, "y": 40, "params": {"factor": 0.5}},
        ],
        "edges": [],
    }
)
SWITCH = "ControlOrMeta+Alt+U"
BUTTON = "#ed-switch"
VIEW_BUTTON = "#vw-switch"
FRONT = "#ed-tabs .ed-tab[aria-selected=true]"
EDITOR = "#editor-area .ed-pane:not([hidden]) .cm-content"
DECK_TAB = "#ed-tabs [data-view='slides.edit']"


def deck_name(page):
    """The file name of the deck the page opened, as the host's header shows it."""
    page.wait_for_function("document.querySelector('#file').textContent")
    return page.inner_text("#file")


def front_is(page, view):
    """True when the tab in front is `view` (`code` or a plugin view id)."""
    return page.get_attribute(FRONT, "data-view") == view if page.locator(FRONT).count() else False


def deck_page(open_deck):
    """The editor on EDITOR_DECK, with the deck alone in the strip."""
    return ready(open_deck(EDITOR_DECK, **VIEW))


def to_text(page):
    """Switch the deck to its text tab by the key and wait for the editor."""
    page.keyboard.press(SWITCH)
    page.wait_for_selector(EDITOR)
    assert front_is(page, "code")


def test_the_button_is_there_with_the_deck_alone_and_the_key_and_button_switch_both_ways(
    open_deck,
):
    page = deck_page(open_deck)
    assert page.is_visible(BUTTON) and page.locator("#ed-tabs").is_hidden()
    assert page.get_attribute(BUTTON, "title") == "Show the source text (Option+Cmd+U)"
    assert page.inner_text(BUTTON).strip() == "Slides source"  # the view's name and what it shows
    to_text(page)
    assert page.inner_text(BUTTON).strip() == "Slides"  # the name of the view it goes to
    assert page.inner_text(EDITOR).startswith("# A")  # the deck's text, as the file holds it
    assert page.get_attribute(BUTTON, "title") == "Show in its view (Option+Cmd+U)"
    page.keyboard.press(SWITCH)
    until(lambda: front_is(page, "slides.edit"))
    assert page.is_hidden("#editor-area")
    page.click(BUTTON)  # the button goes the same way as the key
    page.wait_for_selector(EDITOR)
    assert front_is(page, "code")
    page.click(BUTTON)
    until(lambda: front_is(page, "slides.edit"))


def test_the_view_tab_button_has_the_same_label_and_switches_both_ways(open_deck):
    page = deck_page(open_deck)
    page.click("#tab-view")
    assert page.is_visible(VIEW_BUTTON)
    assert page.inner_text(VIEW_BUTTON).strip() == "Slides source"
    assert page.get_attribute(VIEW_BUTTON, "title") == "Show the source text (Option+Cmd+U)"
    page.click(VIEW_BUTTON)
    page.wait_for_selector(EDITOR)
    assert front_is(page, "code")
    page.click("#tab-view")
    assert page.inner_text(VIEW_BUTTON).strip() == "Slides"
    page.click(VIEW_BUTTON)
    until(lambda: front_is(page, "slides.edit"))


def test_an_edit_typed_in_the_text_tab_shows_on_the_slide_unsaved_and_saving_cleans_both(
    open_deck, rig
):
    page = deck_page(open_deck)
    to_text(page)
    page.click(EDITOR)
    page.keyboard.press("ControlOrMeta+End")
    page.keyboard.type("\n---\n# Typed")
    page.click(BUTTON)
    until(lambda: front_is(page, "slides.edit"))
    page.wait_for_function("document.querySelector('#pos')?.textContent.endsWith('/4')")
    assert page.is_visible("#dirty") and not rig.saved  # one model, unsaved
    to_text(page)
    page.keyboard.press("ControlOrMeta+S")  # saved through the deck's own transport
    until(lambda: len(rig.saved) == 1 and rig.saved[0]["text"].endswith("# Typed"))
    page.wait_for_selector("#dirty", state="hidden")
    assert page.locator("#ed-tabs .ed-tab.dirty").count() == 0
    assert page.locator(EDITOR).inner_text().endswith("# Typed")


def test_a_slide_edit_shows_in_the_open_text_tab_and_cmd_z_there_takes_it_back(open_deck):
    page = deck_page(open_deck)
    to_text(page)
    page.click(BUTTON)
    until(lambda: front_is(page, "slides.edit"))
    page.mouse.click(*centre(page, B))
    page.keyboard.press("ArrowRight")  # nudge block b: x=10 becomes x=10.1
    to_text(page)
    until(lambda: "x=10.1" in page.inner_text(EDITOR))
    page.click(EDITOR)
    page.keyboard.press("ControlOrMeta+Z")  # the deck's one history, from the text tab
    until(lambda: "x=10.1" not in page.inner_text(EDITOR) and "x=10 " in page.inner_text(EDITOR))
    page.click(BUTTON)
    until(lambda: front_is(page, "slides.edit"))
    assert near(style(page, B, "left"), 10)


def test_a_code_tab_of_a_file_no_view_shows_has_no_button_and_the_key_does_nothing(
    workspace_page,
):
    page, folder, _ = workspace_page
    put(f"{folder}/tool.py", "x = 1\n")
    page.click("#ibar [data-view=explorer]")
    page.click("#ftree .kids[data-root=workspace] .ff:text-is('tool.py')")
    page.wait_for_selector(EDITOR)
    assert page.is_hidden(BUTTON)
    page.click("#tab-view")
    assert page.is_hidden(VIEW_BUTTON)
    page.keyboard.press(SWITCH)
    assert front_is(page, "code") and page.inner_text(FRONT) == "tool.py"
    assert page.errors == []


def test_the_view_menu_item_switches_the_deck_to_its_text(open_deck):
    """The window evaluates the `text` event when its View item is chosen; the page switches."""
    page = ready(
        open_deck(
            EDITOR_DECK,
            before=lambda pg: (
                pg.add_init_script("window.skydeAppWindow = true;"),
                pg.route("**/api/app/menu*", lambda route: route.fulfill(status=204)),
            ),
            **VIEW,
        )
    )
    page.evaluate(
        "d => document.dispatchEvent(new CustomEvent('skyde-app-menu', { detail: d }))",
        {"action": "text"},
    )
    page.wait_for_selector(EDITOR)
    assert front_is(page, "code") and page.inner_text(FRONT) == deck_name(page)


def test_a_text_tab_opened_first_joins_the_view_document_when_the_view_opens_it(
    workspace_page,
):
    page, folder, _ = workspace_page
    put(f"{folder}/g.graph.json", GRAPH)
    # the Explorer opens a graph file in its view, so the text tab is made by the editor's own door
    page.evaluate(
        "import('./codeedit.js').then((m) => m.open({root: 'workspace', path: 'g.graph.json'}))"
    )
    page.wait_for_selector(EDITOR)
    page.evaluate(
        "import('./plugins.js').then((m) => m.open({root: 'workspace', path: 'g.graph.json'}))"
    )
    until(lambda: page.locator("#ed-tabs [data-view='graph.edit']").count() == 1)
    page.click("#ed-tabs [data-view=code]")
    page.click(EDITOR)
    page.keyboard.press("ControlOrMeta+A")
    page.keyboard.insert_text(TWO_NODES)  # no key events: the editor closes no brackets
    graph_tab = "#ed-tabs [data-view='graph.edit']"
    until(lambda: "dirty" in page.get_attribute(graph_tab, "class"))
    page.click(BUTTON)
    until(lambda: front_is(page, "graph.edit"))
    until(lambda: page.locator(NODES).count() == 2)  # the view shows the text tab's edit
    page.click(BUTTON)
    page.wait_for_selector(EDITOR)
    page.keyboard.press("ControlOrMeta+S")
    until(lambda: "n3" not in pathlib.Path(f"{folder}/g.graph.json").read_text())
    until(lambda: page.locator("#ed-tabs .ed-tab.dirty").count() == 0)
    assert page.errors == []


def test_the_view_tab_with_the_longer_label_fits_at_1280(open_deck):
    page = ready(open_deck(EDITOR_DECK, viewport={"width": 1280, "height": 800}))
    page.click("#tab-view")
    assert page.inner_text(VIEW_BUTTON).strip() == "Slides source"
    page.wait_for_function(
        "document.querySelector('#rgroups [data-panel=view] .rb-group.rb-compact')"
    )
    assert page.evaluate(
        "(() => { const g = document.getElementById('rgroups');"
        " return g.scrollWidth <= g.clientWidth + 1; })()"
    )
