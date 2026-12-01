"""Item opacity: the pane's Opacity group, how each kind fades, the Edit-mode outline, fade-in."""

import pytest
from helpers import PNG, VIEW, click, connect, css, open_presenter, ready, save

IMAGE = f"![](data:image/png;base64,{PNG})"
DECK = f"""# O
```{{code-cell}} python
:id: c
:x: 5
:y: 10
:w: 40
:h: 25
stream
```
```{{output}} c
:id: o
:x: 55
:y: 10
:w: 40
:h: 25
```
::: block {{#t x=5 y=45 w=25 h=15}}
Words
:::
::: block {{#i x=35 y=45 w=15 h=20}}
{IMAGE}
:::
::: shape {{#s x=55 y=45 w=15 h=15 kind=rect}}
:::
```{{qr}}
:for: remote
:x: 75
:y: 45
:w: 15
:h: 20
```
"""
KINDS = {
    "cell": ".slot[data-for=c]",
    "output": ".slot[data-output=c]",
    "text": ".slot[data-block=t]",
    "image": ".slot[data-block=i]",
    "shape": ".slot[data-block=s]",
    "qr": ".slot[data-qr]",
}
OUTLINE = "#stage .slot[data-output=c]"


def open_page(open_deck, text=DECK, **kw):
    return ready(open_deck(text, **VIEW, **kw))


def pick(p, sel):
    """Select the item `sel`: a cell by its grip tab (its body is the editor), others by a click."""
    if p.query_selector(sel + " > .grip") and "data-for" in sel:
        p.hover(sel)
        click(p, sel + " > .grip")
    else:
        click(p, sel)
    p.wait_for_selector("#fmt-opacity", state="visible")


def set_field(p, value):
    p.fill("#fmt-op", str(value))
    p.press("#fmt-op", "Enter")


def with_opacity(item, value):
    """DECK with the output box `o` given `value` as its opacity option."""
    return DECK.replace(":id: o\n", f":id: o\n:opacity: {value}\n")


@pytest.mark.parametrize("kind", list(KINDS))
def test_the_opacity_group_is_shown_for_every_kind_with_slider_and_field_in_sync(open_deck, kind):
    p = open_page(open_deck)
    assert p.is_hidden("#fmt-opacity")  # nothing selected
    pick(p, KINDS[kind])
    assert p.input_value("#fmt-op") == "100" and p.input_value("#fmt-op-range") == "100"
    set_field(p, 35)
    p.wait_for_function("document.querySelector('#fmt-op-range').value === '35'")
    p.evaluate(
        "const r = document.querySelector('#fmt-op-range'); r.value = 60;"
        "r.dispatchEvent(new Event('input', {bubbles: true}));"
    )
    assert p.input_value("#fmt-op") == "60"  # the drag shows in the field at once
    assert p.errors == []


def test_a_picture_loading_during_a_slider_drag_keeps_the_dragged_value(open_deck):
    p = open_page(open_deck)
    pick(p, KINDS["image"])
    set_field(p, 35)
    p.wait_for_function("document.querySelector('#fmt-op-range').value === '35'")
    p.evaluate(
        "const r = document.querySelector('#fmt-op-range'); r.value = 60;"
        "r.dispatchEvent(new Event('input', {bubbles: true}));"
        # the slide's picture finishes loading mid-drag: the stage re-selects the item
        "document.querySelector('#stage .slot[data-block=i] img').dispatchEvent(new Event('load'));"
    )
    # the value under the pointer, not the deck's 35
    assert p.input_value("#fmt-op") == "60" and p.input_value("#fmt-op-range") == "60"


def test_a_slider_drag_previews_live_and_writes_one_undo_step(open_deck, rig):
    p = open_page(open_deck)
    pick(p, KINDS["image"])
    p.evaluate(
        "const r = document.querySelector('#fmt-op-range');"
        "for (const v of [90, 70, 30]) { r.value = v;"
        " r.dispatchEvent(new Event('input', {bubbles: true})); }"
    )
    assert css(p, KINDS["image"] + " > .block", "opacity") == "0.3"  # drawn before the release
    assert save(p, rig) == DECK  # nothing is written while dragging
    p.evaluate("document.querySelector('#fmt-op-range').dispatchEvent(new Event('change'))")
    assert "{#i x=35 y=45 w=15 h=20 opacity=30}" in save(p, rig)
    p.evaluate("document.activeElement.blur()")
    p.keyboard.press("ControlOrMeta+z")
    assert save(p, rig) == DECK and p.errors == []


def test_a_multi_selection_gets_the_value_on_every_item(open_deck, rig):
    p = open_page(open_deck)
    pick(p, KINDS["text"])
    click(p, KINDS["image"], "Shift")
    set_field(p, 50)
    t = save(p, rig)
    assert "{#t x=5 y=45 w=25 h=15 opacity=50}" in t and "w=15 h=20 opacity=50}" in t


def test_a_cell_at_zero_shows_its_code_without_a_panel_and_an_image_fades_whole(open_deck):
    p = open_page(open_deck)
    pick(p, KINDS["cell"])
    set_field(p, 0)
    cell = KINDS["cell"] + " > .cell"
    p.wait_for_function(
        "s => getComputedStyle(document.querySelector(s)).backgroundColor.endsWith('/ 0)')",
        arg=cell,
    )
    assert css(p, cell, "borderTopColor").endswith("/ 0)")
    assert css(p, cell + " .cm-content", "opacity") == "1" and "stream" in p.inner_text(cell)
    pick(p, KINDS["image"])
    set_field(p, 50)
    p.wait_for_function(
        "s => getComputedStyle(document.querySelector(s)).opacity === '0.5'",
        arg=KINDS["image"] + " > .block",
    )
    assert css(p, KINDS["image"], "opacity") == "1"  # the edit handles stay visible


def test_a_shape_keeps_its_meaning_the_fill_fades_and_the_item_does_not(open_deck, rig):
    p = open_page(open_deck)
    pick(p, KINDS["shape"])
    set_field(p, 40)
    p.wait_for_function(
        "s => getComputedStyle(document.querySelector(s)).fillOpacity === '0.4'",
        arg=KINDS["shape"] + " rect",
    )
    assert css(p, KINDS["shape"] + " > .block", "opacity") == "1"
    assert "kind=rect opacity=40}" in save(p, rig)


def test_an_empty_output_box_at_zero_has_a_dashed_outline_in_edit_mode_only(open_deck):
    p = open_page(open_deck, with_opacity(DECK, 0))
    assert css(p, OUTLINE, "outlineStyle") == "dashed"  # empty and invisible: findable
    # a preview, a thumbnail or a render is drawn outside #stage
    assert (
        p.evaluate(
            "(s) => { const f = document.createElement('div'); f.className = 'pv-frame';"
            " f.append(document.querySelector('.slide').cloneNode(true)); document.body.append(f);"
            " return getComputedStyle(f.querySelector(s)).outlineStyle; }",
            ".slot[data-output=c]",
        )
        == "none"
    )
    p.keyboard.press("f")
    p.wait_for_function("document.querySelector('.deck-root').classList.contains('presenting')")
    assert css(p, ".slot[data-output=c]", "outlineStyle") == "none"
    pp = open_presenter(p)
    assert (
        pp.evaluate(
            "getComputedStyle(document.querySelector('#pv-cur .slot[data-output=c]')).outlineStyle"
        )
        == "none"
    )
    assert p.errors == []


def test_an_output_box_has_no_panel_and_fades_whole_from_zero_to_one_hundred(open_deck):
    out = ".slot[data-output=c] > .out"
    p = open_page(open_deck)
    assert css(p, OUTLINE, "outlineStyle") == "none"  # no outline of its own when empty
    for value in ("0", "35", "99"):
        q = open_page(open_deck, with_opacity(DECK, value))
        assert css(q, out, "opacity") == f"{int(value) / 100:g}"
        assert css(q, out, "borderTopWidth") == "0px"  # fading adds no panel
        assert q.errors == []


def test_a_filled_output_box_and_a_visible_one_have_no_outline(open_deck):
    p = open_page(open_deck, with_opacity(DECK, 0))
    connect(p)
    p.hover(".slot[data-output=c]")
    p.click(".slot[data-output=c] > .runb")
    p.wait_for_function("document.querySelector('.slot[data-output=c] .out').firstChild")
    p.mouse.move(2, 2)
    assert css(p, OUTLINE, "outlineStyle") == "none"
    q = open_page(open_deck, with_opacity(DECK, 60))
    assert css(q, OUTLINE, "outlineStyle") == "none"


# counts the animations started on output areas (the page calls Element.animate)
FADE_RUN = (
    "(() => { window.fades = 0; const start = Element.prototype.animate;"
    " Element.prototype.animate = function (...args) {"
    " if (this.classList?.contains('out')) fades++; return start.apply(this, args); }; })()"
)


@pytest.mark.parametrize(
    ("fade_in", "reduced", "fades"), [(True, False, 1), (False, False, 0), (True, True, 0)]
)
def test_fade_in_animates_the_first_output_only_when_asked_and_motion_allowed(
    open_deck, fade_in, reduced, fades
):
    text = DECK.replace(":id: o\n", ":id: o\n:fade-in: true\n" if fade_in else ":id: o\n")
    p = open_page(open_deck, text, **({"reduced_motion": "reduce"} if reduced else {}))
    connect(p)
    p.evaluate(FADE_RUN)
    p.hover(".slot[data-output=c]")
    p.click(".slot[data-output=c] > .runb")
    p.wait_for_function("document.querySelector('.slot[data-output=c] .out').firstChild")
    p.evaluate("new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))")
    assert p.evaluate("fades") == fades and p.errors == []


def test_the_appear_menu_writes_and_removes_fade_in_for_a_cell_and_an_output_box(open_deck, rig):
    p = open_page(open_deck)
    pick(p, KINDS["cell"])
    p.click("#fmt [data-m=app]")
    assert "on" not in (p.get_attribute("#menu button:has-text('Fade in')", "class") or "")
    p.click("#menu button:has-text('Fade in new output')")
    assert ":fade-in: true\n:id: c" in save(p, rig)
    p.click("#fmt [data-m=app]")
    assert "on" in p.get_attribute("#menu button:has-text('Fade in')", "class")
    p.keyboard.press("Escape")
    pick(p, KINDS["output"])
    p.click("#fmt [data-m=app]")
    p.click("#menu button:has-text('Fade in new output')")
    assert save(p, rig).count(":fade-in: true") == 2
    pick(p, KINDS["text"])
    p.click("#fmt [data-m=app]")
    assert p.is_disabled("#menu button:has-text('Fade in new output')")
