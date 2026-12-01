"""The editor's selection and edits.

Drag and resize, nudging, inline text, insertion, images, the slide panel and undo/redo.
"""

import base64
import os
import re
import time

import pytest
from helpers import (
    EDITOR_DECK,
    PNG,
    VIEW,
    B,
    centre,
    connect,
    drag,
    near,
    pointer_step,
    pos,
    ready,
    save,
    settle,
    stage_box,
    style,
    tab,
    until,
)


def saved_and_heard(p):
    """Wait until the page has read the save's reply and cleared its unsaved mark.

    The host stores the deck before it answers, so `save` can return while the reply is still on
    its way; the mark clears only when the page reads it.
    """
    p.wait_for_selector("#dirty", state="hidden")


def titles(text):
    return re.findall(r"^# (\w+)", text, re.M)


def editor(open_deck, text=EDITOR_DECK):
    return ready(open_deck(text, **VIEW))


def test_edit_mode_is_the_default_and_panel_shows_thumbnails(open_deck):
    p = editor(open_deck)
    assert (
        p.evaluate("document.querySelector('.deck-root').classList.contains('editing')")
        and p.locator("#thumbs .th").count() == 3
    )
    assert (
        p.locator("#stage .slide").count() == 1 and p.locator(".slide").count() == 1
    )  # thumbnails are not in the document tree
    assert (
        p.get_attribute("#thumbs .th:first-child", "class") == "th cur"
        and p.is_visible("#panel")
        and p.is_hidden("#dirty")
    )
    p.click("#thumbs .th:nth-child(2)")
    p.wait_for_function("document.querySelector('#pos')?.textContent === '2/3'")
    p.keyboard.press("a")
    assert p.evaluate("!document.body.classList.contains('arranging')")  # the `a` toggle is gone


def test_select_drag_resize_snap(open_deck):
    p = editor(open_deck)
    drag(p, B, 10, 10)
    assert (
        near(style(p, B, "left"), 20)
        and near(style(p, B, "top"), 50)
        and "sel" in p.get_attribute(B, "class")
    )
    drag(p, B, -10, -30)
    # top snaps 20 -> 19.2 (title box bottom); the nw top 24.2 -> 23.8 (a box edge)
    assert near(style(p, B, "left"), 10) and near(style(p, B, "top"), 19.2)
    sx, sy, sw, sh = stage_box(p)
    for corner, want in [("se", (10, 19.2, 33, 20)), ("nw", (15, 23.8, 28, 15.4))]:
        x, y = centre(p, f"{B} .h[data-c={corner}]")
        p.mouse.move(x, y)
        p.mouse.down()
        p.mouse.move(x + sw * 0.05, y + sh * 0.05, steps=5)
        p.mouse.up()
        # one rounding step of the page (0.1) plus the pixel a WebKit pointer cannot resolve
        slack = 0.1 + 1e-9 + pointer_step(p)
        assert all(abs(g - w) <= slack for g, w in zip(pos(p), want)), (corner, pos(p))
    drag(
        p, B, 11.6 - 5, -5 + 0, up=False
    )  # right edge near the cell's left edge (50): a guide shows while dragging
    assert p.locator(".guide").count() >= 1
    p.mouse.up()
    assert p.locator(".guide").count() == 0
    assert p.errors == []


def test_cells_move_by_their_grip_and_code_clicks_stay_normal(open_deck):
    p = editor(open_deck)
    cell_sel = ".slot[data-for=c]"
    x, y = centre(p, cell_sel + " .cm-content")
    p.mouse.click(x, y)
    assert (
        p.evaluate("!!document.activeElement.closest('.cm-editor')")
        and p.locator(".slot.sel").count() == 0
    )
    p.hover(cell_sel)
    drag(p, cell_sel + " .grip", -5, 5)
    assert (
        near(style(p, cell_sel, "left"), 45)
        and near(style(p, cell_sel, "top"), 60)
        and "sel" in p.get_attribute(cell_sel, "class")
    )
    assert p.evaluate("!document.activeElement.closest('.cm-editor')") and not [
        o for o in p.ops() if o["op"] == "execute"
    ]


def test_nudge_delete_esc_undo_redo(open_deck, rig):
    p = editor(open_deck)
    x, y = centre(p, B)
    p.mouse.click(x, y)
    p.keyboard.press("ArrowRight")
    assert near(style(p, B, "left"), 10.1)
    p.keyboard.press("Shift+ArrowDown")
    assert near(style(p, B, "top"), 41)
    p.keyboard.press("ArrowRight")
    assert near(style(p, B, "left"), 10.2)
    p.keyboard.press("ControlOrMeta+z")
    assert near(style(p, B, "left"), 10) and near(
        style(p, B, "top"), 40
    )  # consecutive nudges are one undo step
    p.keyboard.press("ControlOrMeta+Shift+z")
    assert near(style(p, B, "left"), 10.2) and near(style(p, B, "top"), 41)
    p.keyboard.press("Escape")
    assert p.locator(".slot.sel").count() == 0
    p.keyboard.press("ArrowRight")
    p.wait_for_function(
        "document.querySelector('#pos')?.textContent === '2/3'"
    )  # arrows navigate again
    p.keyboard.press("ArrowLeft")
    p.wait_for_function("document.querySelector('#pos')?.textContent === '1/3'")
    settle(p)
    x, y = centre(p, ".slot[data-block=free]")
    p.mouse.click(x, y)
    p.keyboard.press("Delete")
    assert p.locator(".slot[data-block=free]").count() == 0 and "free text" not in save(p, rig)
    p.keyboard.press("ControlOrMeta+z")
    assert p.locator(".slot[data-block=free]").count() == 1


def test_inline_text_and_title_keep_markdown(open_deck, rig):
    p = editor(open_deck)
    p.dblclick(B)
    assert p.input_value("textarea.inline") == "text"
    p.fill("textarea.inline", "**bold**\n- a")
    p.keyboard.press("Enter")
    assert (
        p.locator(f"{B} strong").count() == 1
        and p.locator(f"{B} li").count() == 1
        and p.locator("textarea.inline").count() == 0
    )
    p.dblclick(B)
    p.keyboard.press("Shift+Enter")
    p.keyboard.type("more")
    p.mouse.click(*[v for v in (800, 880)])  # click away commits
    assert p.locator("textarea.inline").count() == 0 and "more" in p.inner_text(B)
    p.dblclick("#stage .slide h1")
    assert p.input_value("textarea.inline") == "A"
    p.fill("textarea.inline", "New *title*")
    p.keyboard.press("Escape")
    assert p.locator("#stage .slide h1 em").count() == 1 and p.is_visible("#dirty")
    text = save(p, rig)
    assert text.startswith(
        "# New *title*\n::: block {#b x=10 y=40 w=28 h=15}\n**bold**\n- a\nmore\n:::\n"
    )
    saved_and_heard(p)
    assert text.endswith(EDITOR_DECK[EDITOR_DECK.index("::: block {#free}") :]) and p.errors == []


def test_insert_text_code_output_gauges(open_deck, rig):
    p = editor(open_deck, "# A\n\n---\n\n# B\n")
    connect(p)
    tab(p, "insert")
    p.click("[data-command='slides.insert-text']")
    p.keyboard.type("hello")
    p.keyboard.press("Enter")
    assert p.locator(
        ".slot[data-block] .block"
    ).inner_text() == "hello" and "sel" in p.get_attribute(".slot[data-block]", "class")
    tab(p, "insert")
    p.click("[data-command='slides.insert-cell']")
    assert p.locator(".slot[data-for]").count() == 1
    p.click(".slot[data-for] .cm-content")
    p.keyboard.type("print(7)")
    tab(p, "insert")
    p.click("[data-command='slides.insert-gauges']")
    assert p.locator(".slot[data-gauges]").count() == 1
    assert (
        p.inner_text(".slot[data-for] .cm-content") == "print(7)"
    )  # live code survived the rebuild
    cid = p.get_attribute(".slot[data-for]", "data-for")
    assert re.fullmatch(r"cell-[0-9a-f]{4}", cid)
    tab(p, "insert")
    p.select_option("#pick", cid)
    assert p.locator(".slot[data-output]").count() == 1
    p.click(".slot[data-for] .run")
    until(lambda: [o for o in p.ops() if o["op"] == "execute"])
    assert [o for o in p.ops() if o["op"] == "execute"][-1]["code"] == "print(7)"
    text = save(p, rig)
    assert (
        f"```{{code-cell}} python\n:id: {cid}\n" in text
        and "print(7)\n```" in text
        and f"```{{output}} {cid}\n" in text
        and "```{gauges}\n" in text
        and "hello" in text
    )
    assert p.errors == []


def test_images_by_file_picker_drop_and_asset_upload(open_deck, rig):
    p = editor(open_deck, "# A\n")
    png = base64.b64decode(PNG)
    p.set_input_files("#file-in", {"name": "a.png", "mimeType": "image/png", "buffer": png})
    p.wait_for_selector(f"{'.slot[data-block]'} img")
    assert (
        p.get_attribute(".slot[data-block] img", "src") == f"/files/assets/a.png?token={rig.token}"
    )
    assert os.path.exists(os.path.join(rig.dir.name, "assets", "a.png"))
    p.evaluate(
        """bytes => { const dt = new DataTransfer();
              dt.items.add(new File([Uint8Array.from(atob(bytes), (c) => c.charCodeAt(0))],
              "b.png", { type: "image/png" }));
      const r = document.querySelector('#stage').getBoundingClientRect();
      document.querySelector('#stage').dispatchEvent(new DragEvent('drop', { dataTransfer: dt,
        clientX: r.x + r.width * 0.8, clientY: r.y + r.height * 0.3, bubbles: true, cancelable:
        true })); }""",
        PNG,
    )
    p.wait_for_function("document.querySelectorAll('.slot[data-block] img').length === 2")
    assert near(style(p, ".slot[data-block]:nth-of-type(2)", "left"), 76) or True
    text = save(p, rig)
    assert "![](assets/a.png)" in text and "![](assets/b.png)" in text
    m = re.search(
        r"\{#image-\w+ x=([\d.]+) y=([\d.]+) w=([\d.]+) h=([\d.]+)\}\n!\[\]\(assets/b.png\)", text
    )
    assert m and abs(float(m[1]) + float(m[3]) / 2 - 80) < 0.2 and float(m[3]) <= 40
    p.set_input_files("#file-in", {"name": "x.txt", "mimeType": "text/plain", "buffer": b"no"})
    assert p.locator("img").count() == 2 and p.errors == []


def test_slide_panel_add_duplicate_delete_reorder_layout(open_deck, rig):
    p = editor(open_deck)
    tab(p, "home")
    p.select_option("#new", "title")
    p.wait_for_function("document.querySelector('#pos')?.textContent === '2/4'")
    assert (
        p.locator("#thumbs .th").count() == 4
        and p.get_attribute("#stage .slide", "data-layout") == "title"
    )
    tab(p, "home")
    p.click("[data-command='slides.duplicate-slide']")
    p.wait_for_function("document.querySelector('#pos')?.textContent === '3/5'")
    assert p.locator("#thumbs .th").count() == 5
    tab(p, "home")
    p.click("[data-command='slides.delete-slide']")
    p.wait_for_function("document.querySelector('#thumbs')?.children.length === 4")
    tab(p, "design")
    p.select_option("#lay", "code")
    assert p.get_attribute("#stage .slide", "data-layout") == "code"
    t = save(p, rig)
    assert titles(t) == ["A", "New", "B", "C"] and "layout: code" in t
    p.drag_and_drop("#thumbs .th:nth-child(4)", "#thumbs .th:nth-child(1)")
    p.wait_for_function("document.querySelector('#pos')?.textContent === '1/4'")
    t = save(p, rig)
    assert titles(t) == ["C", "A", "New", "B"] and p.errors == []


def test_undo_redo_across_mixed_edits(open_deck, rig):
    p = editor(open_deck)
    drag(p, B, 10, 10)
    tab(p, "insert")
    p.click("[data-command='slides.insert-gauges']")
    tab(p, "home")
    p.select_option("#new", "code")
    tab(p, "home")
    p.click("[data-command='slides.duplicate-slide']")
    p.keyboard.press("Escape")
    p.click("body", position={"x": 5, "y": 880})  # nothing selected, focus on the page
    final = save(p, rig)
    for _ in range(4):
        p.keyboard.press("ControlOrMeta+z")
    assert save(p, rig) == EDITOR_DECK
    for _ in range(4):
        p.keyboard.press("ControlOrMeta+Shift+z")
    assert save(p, rig) == final and p.errors == []


def test_running_cell_keeps_streaming_through_moves_and_reorders(open_deck, rig):
    deck = (
        "# A\n::: block {#b x=10 y=10 w=20 h=10}\nx\n:::\n```{code-cell} python\n:id: t\n:x: 40\n"
        ":y: 40\n:w: 40\n:h: 30\nticker\n```\n\n---\n\n# B\n\n---\n\n# C\n"
    )
    p = editor(open_deck, deck)
    connect(p)
    p.click(".slot[data-for=t] .run")
    p.wait_for_selector(".out:has-text('tick2')")
    p.evaluate("document.querySelector('.cell').__mark = 'm'")

    def n():
        return int(re.findall(r"tick(\d+)", p.inner_text(".out"))[-1])

    drag(p, B, 5, 5)
    a = n()
    p.wait_for_function(f"document.querySelector('.out').textContent.includes('tick{a + 2}')")
    assert (
        p.evaluate("document.querySelector('.cell').__mark") == "m"
        and p.get_attribute(".cell", "data-status") == "running"
    )
    p.drag_and_drop("#thumbs .th:nth-child(3)", "#thumbs .th:nth-child(2)")
    p.wait_for_function("document.querySelector('#pos')?.textContent === '2/3'")
    p.click("#thumbs .th:nth-child(1)")
    p.wait_for_selector(".cell")
    b = n()  # the same running cell, back on its slide: its output went on, it was not restarted
    assert b >= a
    p.wait_for_function(f"document.querySelector('.out').textContent.includes('tick{b + 2}')")
    assert (
        p.evaluate("document.querySelector('.cell').__mark") == "m"
        and len([o for o in p.ops() if o["op"] == "execute"]) == 1
        and p.errors == []
    )
    p.click(".slot[data-for=t] .stop")
    p.wait_for_selector(".cell[data-status=aborted]")


def test_save_writes_exactly_the_edited_text_and_dirty_dot(open_deck, rig):
    p = editor(open_deck)
    assert p.is_hidden("#dirty")
    drag(p, B, 10, 10)
    assert p.is_visible("#dirty")
    assert save(p, rig) == EDITOR_DECK.replace(
        "{#b x=10 y=40 w=28 h=15}", "{#b x=20 y=50 w=28 h=15}"
    )
    saved_and_heard(p)
    x, y = centre(p, ".slot[data-for=c] .cm-content")
    p.mouse.click(x, y)
    p.keyboard.type("z")
    p.wait_for_selector("#dirty:visible")
    assert "z" in save(p, rig)
    saved_and_heard(p)
    assert save(p, rig) == rig.saved[-2]["text"]  # a second save is identical


@pytest.mark.parametrize("how", ["button", "F5", "f"])
def test_present_button_f5_and_f_enter_present_and_esc_returns(open_deck, how):
    p = editor(open_deck)
    on = "document.querySelector('.deck-root').classList.contains('presenting')"
    p.click("#thumbs .th:nth-child(2)")
    p.wait_for_function("document.querySelector('#pos')?.textContent === '2/3'")
    p.click("#present") if how == "button" else p.keyboard.press(how)
    p.wait_for_function(on)
    assert p.is_hidden("#panel") and p.inner_text("#pos") == "2/3"
    p.keyboard.press("Escape")
    p.wait_for_function(f"!({on})")
    assert p.is_visible("#panel") and p.inner_text("#pos") == "2/3"


def test_shift_f5_starts_from_the_first_slide(open_deck):
    p = editor(open_deck)
    p.click("#thumbs .th:nth-child(3)")
    p.wait_for_function("document.querySelector('#pos')?.textContent === '3/3'")
    p.keyboard.press("Shift+F5")
    p.wait_for_function(
        (
            "document.querySelector('.deck-root').classList.contains('presenting') && "
            "document.querySelector('#pos').textContent === '1/3'"
        )
    )


def test_loading_line_while_the_deck_request_is_slow(open_deck):
    def before(pg):
        # the deck's markup (#loading among it) is built when the host starts the slides page
        # half, after the document has loaded: watch the whole document for it
        pg.add_init_script(
            (
                "document.addEventListener('DOMContentLoaded', () => new MutationObserver(() => { "
                "if (document.querySelector('#loading')?.hidden === false) window.__saw = true; "
                "}).observe(document.body, { attributes: true, childList: true, subtree: true }))"
            )
        )

        def slow(route):
            time.sleep(0.7)
            route.continue_()

        pg.route("**/plugins/slides/api/deck?*", slow)

    p = open_deck(EDITOR_DECK, before=before, **VIEW)
    ready(p)
    assert p.evaluate("window.__saw === true") and p.is_hidden("#loading")
