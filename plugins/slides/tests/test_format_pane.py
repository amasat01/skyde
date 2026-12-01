"""The format pane: docked on the right, open or closed by the user's choice, kept per device."""

import pytest
from helpers import (
    EDITOR_DECK,
    VIEW,
    B,
    click,
    connect,
    css,
    prefer,
    ready,
    right_click,
    save,
    settle,
    stage_box,
)

THEMES = ["glass", "expressive"]


def pane_width(p):
    """The width of the format pane on screen."""
    return p.evaluate("document.getElementById('fmt').getBoundingClientRect().width")


def viewport_width(p):
    """The width of the area the stage is fitted into."""
    return p.evaluate("document.getElementById('viewport').clientWidth")


def open_page(open_deck, **kw):
    """The editor on the deck, its stage laid out for the pane's open or closed state."""
    p = ready(open_deck(EDITOR_DECK, **{**VIEW, **kw}))
    settle(p)
    return p


@pytest.mark.parametrize("theme", THEMES)
def test_the_pane_is_open_by_default_beside_the_stage_with_its_token_width(open_deck, theme):
    p = open_page(open_deck, before=prefer(theme))
    p.wait_for_selector("#fmt", state="visible")
    box = p.evaluate("document.getElementById('fmt').getBoundingClientRect().toJSON()")
    sx, _sy, sw, _sh = stage_box(p)
    assert pane_width(p) == float(css(p, "#fmt", "width")[:-2]) > 200
    assert box["right"] <= VIEW["viewport"]["width"] and box["left"] >= sx + sw - 0.5
    assert p.is_visible("#fmt-bg") and p.is_hidden("#fmt-arr")  # the Slide group: nothing selected


def test_the_stage_keeps_most_of_the_window_beside_the_pane_at_1280(open_deck):
    p = open_page(open_deck, viewport={"width": 1280, "height": 800})
    assert stage_box(p)[2] >= 0.6 * 1280


def test_selecting_and_deselecting_never_move_the_stage_and_the_pane_follows_the_selection(
    open_deck,
):
    p = open_page(open_deck)
    before = stage_box(p)
    click(p, B)
    p.wait_for_selector("#fmt-arr", state="visible")
    assert p.is_hidden("#fmt-bg") and p.is_visible("#fmt-text")
    settle(p)
    assert stage_box(p) == before
    p.keyboard.press("Escape")  # leaves the selection; the pane stays
    p.wait_for_selector("#fmt-bg", state="visible")
    settle(p)
    assert stage_box(p) == before


def test_the_view_button_and_the_close_button_change_the_stage_and_are_remembered(open_deck):
    p = open_page(open_deck)
    open_width = viewport_width(p)
    p.click("#tab-view")
    assert p.get_attribute("[data-command='slides.format-pane']", "aria-pressed") == "true"
    p.click("[data-command='slides.format-pane']")
    p.wait_for_selector("#fmt", state="hidden")
    settle(p)
    assert viewport_width(p) - open_width > 200  # the pane's room goes to the stage
    assert p.get_attribute("[data-command='slides.format-pane']", "aria-pressed") == "false"
    p.reload()
    ready(p)
    assert p.is_hidden("#fmt")
    p.click("#tab-view")
    p.click("[data-command='slides.format-pane']")
    p.wait_for_selector("#fmt", state="visible")
    p.click("#fmt-x")
    p.wait_for_selector("#fmt", state="hidden")
    p.reload()
    ready(p)
    assert p.is_hidden("#fmt")
    p.click("#tab-view")
    p.click("[data-command='slides.format-pane']")
    p.wait_for_selector("#fmt", state="visible")
    p.reload()
    ready(p)
    assert p.is_visible("#fmt")


def test_escape_with_nothing_selected_closes_the_pane_and_is_remembered(open_deck):
    p = open_page(open_deck)
    p.keyboard.press("Escape")
    p.wait_for_selector("#fmt", state="hidden")
    p.reload()
    ready(p)
    assert p.is_hidden("#fmt")


def test_escape_in_a_field_leaves_the_pane_open(open_deck):
    p = open_page(open_deck)
    p.focus("#notes-ed")
    p.keyboard.press("Escape")
    assert p.is_visible("#fmt")


def test_format_background_opens_a_closed_pane(open_deck):
    p = open_page(open_deck)
    p.keyboard.press("Escape")
    p.wait_for_selector("#fmt", state="hidden")
    p.click("#tab-slides-design")
    p.click("[data-command='slides.background']")
    p.wait_for_selector("#fmt-panel", state="visible")
    assert p.is_visible("#fmt")


def test_tab_enters_the_pane_after_the_notes_and_shift_tab_returns(open_deck):
    p = open_page(open_deck)
    click(p, B)
    p.focus("#notes-ed")
    p.keyboard.press("Tab")
    assert p.evaluate("document.activeElement.id") == "fmt-grip"  # the pane's grip comes first
    p.keyboard.press("Tab")
    assert p.evaluate("!!document.activeElement.closest('#fmt')")
    p.keyboard.press("Shift+Tab")
    p.keyboard.press("Shift+Tab")
    assert p.evaluate("document.activeElement.id") == "notes-ed"


def test_the_colour_panel_opens_beside_the_pane_inside_the_window(open_deck):
    p = open_page(open_deck, viewport={"width": 1280, "height": 800})
    click(p, B)
    p.click("#fmt-color")
    p.wait_for_selector("#fmt-panel", state="visible")
    p.click("#fmt-more")
    p.wait_for_selector("#pk-sv", state="visible")
    panel, pane = (
        p.evaluate(f"document.getElementById('{i}').getBoundingClientRect().toJSON()")
        for i in ("fmt-panel", "fmt")
    )
    assert panel["left"] >= 0 and panel["top"] >= 0 and panel["bottom"] <= 800
    assert panel["right"] <= pane["left"] + 0.5


def test_the_pane_is_gone_while_presenting(open_deck):
    p = open_page(open_deck)
    assert p.is_visible("#fmt")
    p.keyboard.press("f")
    p.wait_for_function("document.querySelector('.deck-root').classList.contains('presenting')")
    assert p.is_hidden("#fmt")


CELLS = """# M
```{code-cell} python
:id: c
:x: 5
:y: 15
:w: 40
:h: 25
print(1)
```
```{code-cell} python
:id: d
:x: 5
:y: 55
:w: 40
:h: 25
print(2)
```
"""


def code_px(p, cell):
    """The font size the code of cell `cell` is drawn at."""
    return p.evaluate(
        "c => getComputedStyle(document.querySelector(`.slot[data-for=${c}] .cm-editor`)).fontSize",
        cell,
    )


def select_cell(p, cell):
    """Select the code cell `cell`."""
    right_click(p, f".slot[data-for={cell}] .cm-content")
    p.keyboard.press("Escape")
    p.wait_for_selector(f".slot[data-for={cell}].sel")


def test_the_pane_sets_the_code_size_of_the_selected_cells_and_default_removes_it(open_deck, rig):
    p = ready(open_deck(CELLS, **VIEW))
    connect(p)
    p.wait_for_selector(".slot[data-for=c] .cm-editor")
    select_cell(p, "c")
    assert p.is_visible("#fmt-code-size")
    assert p.input_value("#fmt-code-size") == ""  # the deck's size, named with its pixels
    drawn = round(float(code_px(p, "d")[:-2]))
    assert p.locator("#fmt-code-size option").first.inner_text() == f"Default ({drawn} px)"
    p.select_option("#fmt-code-size", "30")
    text = save(p, rig)
    assert text.count(":code-size: 30") == 1 and text.index(":code-size: 30") < text.index(":id: d")
    assert code_px(p, "c") == "30px" and code_px(p, "d") != "30px"
    assert p.input_value("#fmt-code-size") == "30"
    p.select_option("#fmt-code-size", "")  # Default removes the option
    assert ":code-size:" not in save(p, rig) and code_px(p, "c") != "30px"
    select_cell(p, "c")
    sx, sy, sw, sh = stage_box(p)  # a marquee over both cells
    p.mouse.move(sx + sw * 0.9, sy + sh * 0.03)
    p.mouse.down()
    p.mouse.move(sx + sw * 0.02, sy + sh * 0.97, steps=8)
    p.mouse.up()
    p.wait_for_selector(".slot[data-for=d].sel")
    p.select_option("#fmt-code-size", "36")
    assert save(p, rig).count(":code-size: 36") == 2
    assert code_px(p, "c") == code_px(p, "d") == "36px"
