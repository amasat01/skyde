"""Tests of the format panel.

They cover box size, colour, font and bold, inline markup on a selection, and the colour picker.
"""

from helpers import EDITOR_DECK, VIEW, WEB, B, ready, save, until

THEME = {
    **WEB,
    "tokens": {
        **WEB["tokens"],
        "--accent1": "#aa0000",
        "--accent2": "#00aa66",
        "--font-head": "Headfont",
        "--font-body": "Bodyfont",
    },
}


# the page asks for a theme only when the deck names a template
THEMED_DECK = "---\ntemplate: fixture\n---\n" + EDITOR_DECK


def fmt_page(open_deck):
    return ready(open_deck(THEMED_DECK, theme=THEME, **VIEW))


def pick(p):
    x, y = p.evaluate(
        (
            "(() => { const r = "
            "document.querySelector('.slot[data-block=b]').getBoundingClientRect(); return [r.x + "
            "r.width / 2, r.y + r.height / 2]; })()"
        )
    )
    p.mouse.click(x, y)


def select_word(p, a, b):
    p.evaluate(
        (
            "([a, b]) => { const t = document.querySelector('textarea.inline'); t.focus(); "
            "t.setSelectionRange(a, b); }"
        ),
        [a, b],
    )


def sw(p, title):
    """Click a colour swatch by tooltip (opens the panel first)."""
    if p.is_hidden("#fmt-panel"):
        p.click("#fmt-color")
    p.click(f"#fmt-panel .sw[title='{title}']")


def style(p, prop):
    return p.evaluate(
        "p => getComputedStyle(document.querySelector('.slot[data-block=b] .block'))[p]", prop
    )


def test_whole_box_size_colour_font_bold_apply_and_undo(open_deck, rig):
    p = fmt_page(open_deck)
    assert p.is_hidden("#fmt-text")  # the pane is open, with nothing selected to format
    pick(p)
    p.wait_for_selector("#fmt", state="visible")
    pt = float(p.input_value("#fmt-size"))
    assert pt > 5
    for _ in range(round(40 - pt)):
        p.click("[data-f='size+']")
    sw(p, "Accent 1")
    p.select_option("#fmt-font", "Roboto Mono")
    p.click("[data-f=bold]")
    assert (
        style(p, "fontSize") == "80px"
        and style(p, "color") == "rgb(170, 0, 0)"
        and "Roboto Mono" in style(p, "fontFamily")
        and style(p, "fontWeight") == "700"
    )
    assert (
        p.get_attribute("[data-f=bold]", "aria-pressed") == "true"
        and p.is_disabled("[data-f=sub]")
        and p.input_value("#fmt-size") == "40"
    )
    text = save(p, rig)
    assert '{#b x=10 y=40 w=28 h=15 size=80 color=var(--accent1) font="Roboto Mono" bold}' in text
    p.click("[data-f=bold]")
    assert style(p, "fontWeight") != "700" and "bold}" not in save(p, rig)
    for _ in range(round(40 - pt) + 6):
        p.keyboard.press("ControlOrMeta+z")
    assert save(p, rig) == THEMED_DECK and p.errors == []


def test_inline_markup_around_the_selection(open_deck, rig):
    p = fmt_page(open_deck)
    pick(p)
    p.dblclick(B)
    p.fill("textarea.inline", "a word b")
    select_word(p, 2, 6)
    p.keyboard.press("ControlOrMeta+b")
    assert p.input_value("textarea.inline") == "a **word** b"
    assert (
        p.evaluate(
            (
                "(() => { const t = document.querySelector('textarea.inline'); return "
                "t.value.slice(t.selectionStart, t.selectionEnd); })()"
            )
        )
        == "word"
        and p.locator("textarea.inline").count() == 1
    )
    p.keyboard.press("ControlOrMeta+b")
    assert p.input_value("textarea.inline") == "a word b"
    p.click("[data-f=sup]")
    assert p.input_value("textarea.inline") == "a <sup>word</sup> b"
    sw(p, "Accent 2")
    assert (
        p.input_value("textarea.inline")
        == 'a <sup><span style="color:var(--accent2)">word</span></sup> b'
    )
    p.keyboard.press("Enter")
    assert (
        p.locator(f"{B} sup span").count() == 1
        and p.evaluate(
            "getComputedStyle(document.querySelector('.slot[data-block=b] sup span')).color"
        )
        == "rgb(0, 170, 102)"
    )
    p.dblclick(B)
    p.fill("textarea.inline", "x y")
    select_word(p, 0, 1)
    p.keyboard.press("ControlOrMeta+u")
    p.keyboard.press("ControlOrMeta+i")
    p.keyboard.press("Enter")
    assert "<u>*x*</u> y" in save(p, rig) and p.locator(f"{B} u em").count() == 1
    p.dblclick("#stage .slide h1")
    select_word(p, 0, 1)
    p.keyboard.press("ControlOrMeta+i")
    assert p.input_value("textarea.inline") == "*A*"
    p.keyboard.press("Enter")
    assert p.locator("#stage .slide h1 em").count() == 1 and p.errors == []


def test_empty_selection_while_editing_formats_the_whole_box(open_deck, rig):
    p = fmt_page(open_deck)
    p.dblclick(B)
    p.fill("textarea.inline", "new text")
    select_word(p, 3, 3)
    p.click("[data-f=italic]")
    p.wait_for_selector("textarea.inline", state="detached")
    t = save(p, rig)
    assert "{#b x=10 y=40 w=28 h=15 italic}\nnew text\n" in t and style(p, "fontStyle") == "italic"


def test_font_list_theme_bundled_installed_only_and_bar_visibility(open_deck):
    p = fmt_page(open_deck)
    pick(p)
    p.wait_for_selector("#fmt", state="visible")
    names = p.eval_on_selector_all("#fmt-font option", "o => o.map((x) => x.textContent)")
    assert names[:3] == ["Theme", "Headfont", "Bodyfont"] and names[3:7] == [
        "Inter",
        "Roboto Mono",
        "Mulish",
        "Nixie One",
    ]
    assert p.evaluate(
        """n => { const c = document.createElement('canvas').getContext('2d'), w = (f) =>
              (c.font = f, c.measureText('mmmmwwlli').width);
      return n.every((f) => ['monospace', 'serif', 'sans-serif'].some((g) =>
        w(`72px "${f}", ${g}`) !== w(`72px ${g}`))); }""",
        names[7:],
    )  # the rest is installed
    assert (
        p.eval_on_selector("#fmt-font option:nth-child(4)", "o => o.style.fontFamily")
        == "Inter"  # one-word family names are serialised without quotes
    )
    p.hover(".slot[data-for=c]")
    x, y = p.evaluate(
        (
            "(() => { const r = document.querySelector('.slot[data-for=c] "
            ".grip').getBoundingClientRect(); return [r.x + 5, r.y + 5]; })()"
        )
    )
    p.mouse.click(x, y)
    assert p.is_hidden("#fmt-text")
    pick(p)
    p.wait_for_selector("#fmt", state="visible")
    p.evaluate("window.__skydeTest.present()")
    p.wait_for_function("document.querySelector('.deck-root').classList.contains('presenting')")
    assert p.is_hidden("#fmt")


def test_typed_size_for_the_box_and_for_a_selection(open_deck, rig):
    p = fmt_page(open_deck)
    pick(p)
    p.wait_for_selector("#fmt", state="visible")
    p.fill("#fmt-size", "30")
    p.press("#fmt-size", "Enter")
    until(lambda: style(p, "fontSize") == "60px")
    assert "size=60" in save(p, rig)
    p.dblclick(B)
    p.fill("textarea.inline", "a word b")
    select_word(p, 2, 6)
    p.fill("#fmt-size", "12")
    p.press("#fmt-size", "Enter")
    assert (
        p.input_value("textarea.inline") == 'a <span style="font-size:24px">word</span> b'
        and p.locator("textarea.inline").count() == 1
        and p.errors == []
    )


def test_colour_panel_grid_standard_row_automatic_and_esc(open_deck, rig):
    p = fmt_page(open_deck)
    pick(p)
    p.wait_for_selector("#fmt", state="visible")
    assert (
        p.is_hidden("#fmt-panel")
        and p.locator("#fmt input[type=color], #fmt-colors .sw").count() == 0
    )
    p.click("#fmt-color")
    assert p.is_visible("#fmt-panel") and p.get_attribute("#fmt-color", "aria-expanded") == "true"
    cols = p.eval_on_selector_all("#fmt-theme .sw", "bs => bs.map((b) => b.dataset.c)")
    assert len(cols) == 4 * 6 and cols[:6] == ["var(--bg)"] + [
        f"color-mix(in srgb, var(--bg) {n}%, black)" for n in (95, 85, 75, 65, 50)
    ]  # light base: darker 5/15/25/35/50
    assert cols[6:12] == ["var(--fg)"] + [
        f"color-mix(in srgb, var(--fg) {n}%, white)" for n in (50, 65, 75, 85, 95)
    ]  # dark base: lighter 50/35/25/15/5
    assert cols[12:18] == ["var(--accent1)"] + [
        f"color-mix(in srgb, var(--accent1) {n}%, {o})"
        for n, o in ((20, "white"), (40, "white"), (60, "white"), (75, "black"), (50, "black"))
    ]  # mid base
    assert p.get_attribute("#fmt-theme .sw >> nth=2", "title") == "Background, darker 15 %"
    gap = p.evaluate(
        (
            "(() => { const b = [...document.querySelectorAll('#fmt-theme .sw')].slice(5, "
            "7).map((x) => x.getBoundingClientRect()); return b[1].left - b[0].right; })()"
        )
    )
    assert gap < 10  # grid packed like the standard row
    assert p.get_attribute(
        "#fmt-theme .sw >> nth=14", "title"
    ) == "Accent 1, lighter 60 %" and p.eval_on_selector_all(
        "#fmt-std .sw", "bs => bs.map((b) => b.dataset.c)"
    )[:2] == ["#c00000", "#ff0000"]
    p.keyboard.press("Escape")
    assert (
        p.is_hidden("#fmt-panel")
        and p.evaluate("!!document.querySelector('#fmt')")
        and p.is_visible("#fmt")
    )
    sw(p, "Accent 1, lighter 60 %")  # on the whole box: an attribute that follows the theme
    t = save(p, rig)
    assert 'color="color-mix(in srgb, var(--accent1) 40%, white)"' in t
    assert style(p, "color") == p.evaluate(
        (
            "(() => { const d = document.createElement('i'); d.style.color = 'color-mix(in srgb, "
            "#aa0000 40%, white)'; document.body.append(d); return getComputedStyle(d).color; })()"
        )
    )
    sw(p, "Red")
    assert "color=#ff0000" in save(p, rig) and style(p, "color") == "rgb(255, 0, 0)"
    p.click("#fmt-color")
    p.click("#fmt-auto")
    assert "color=" not in save(p, rig) and p.is_hidden("#fmt-panel")
    p.click("#fmt-color")
    p.keyboard.press("Tab")
    p.focus("#fmt-theme .sw >> nth=0")
    p.keyboard.press("ArrowDown")
    assert p.evaluate("document.activeElement.title") == "Background, darker 5 %"
    p.keyboard.press("ArrowRight")
    assert p.evaluate("document.activeElement.title") == "Text, lighter 50 %"


def test_standard_colour_on_a_selection_keeps_the_selection(open_deck):
    p = fmt_page(open_deck)
    pick(p)
    p.dblclick(B)
    p.fill("textarea.inline", "a word b")
    select_word(p, 2, 6)
    sw(p, "Red")
    assert p.input_value("textarea.inline") == 'a <span style="color:#ff0000">word</span> b'
    assert (
        p.evaluate(
            (
                "(() => { const t = document.querySelector('textarea.inline'); return "
                "t.value.slice(t.selectionStart, t.selectionEnd); })()"
            )
        )
        == "word"
        and p.locator("textarea.inline").count() == 1
    )


def test_more_colours_picker_drag_hex_apply_and_cancel(open_deck, rig):
    p = fmt_page(open_deck)
    pick(p)
    p.click("#fmt-color")
    p.click("#fmt-more")
    assert p.is_visible("#pk-sv") and p.is_hidden("#fmt-theme")
    before = p.input_value("#pk-hex")
    b = p.locator("#pk-sv").bounding_box()
    p.mouse.move(b["x"] + b["width"] * 0.25, b["y"] + b["height"] * 0.25)
    p.mouse.down()
    p.mouse.move(b["x"] + b["width"] * 0.5, b["y"] + b["height"] * 0.5)
    p.mouse.up()
    mid = p.input_value("#pk-hex")
    assert mid != before
    h = p.locator("#pk-hue").bounding_box()
    p.mouse.click(h["x"] + h["width"] * 0.34, h["y"] + 5)  # ~ green-cyan
    after = p.input_value("#pk-hex")
    assert after != mid and p.evaluate(
        "getComputedStyle(document.querySelector('#pk-prev')).backgroundColor"
    ) == p.evaluate(
        (
            "(h) => { const d = document.createElement('i'); d.style.color = h; "
            "document.body.append(d); return getComputedStyle(d).color; }"
        ),
        after,
    )
    p.fill("#pk-hex", "#123456")
    p.keyboard.press("Enter")
    assert (
        "color=#123456" in save(p, rig)
        and style(p, "color") == "rgb(18, 52, 86)"
        and p.is_hidden("#fmt-panel")
    )
    p.click("#fmt-color")
    p.click("#fmt-more")
    p.click("#pk-sv", position={"x": 5, "y": 5})
    p.click("#pk-cancel")
    assert p.is_hidden("#fmt-panel") and "color=#123456" in save(p, rig)
    p.click("#fmt-color")
    p.click("#fmt-more")
    p.focus("#pk-sv")
    n0 = p.input_value("#pk-hex")
    p.keyboard.press("ArrowRight")
    assert p.input_value("#pk-hex") != n0
    p.keyboard.press("Escape")
    assert p.is_hidden("#fmt-panel") and p.errors == []


def test_horizontal_and_vertical_alignment_of_the_box(open_deck, rig):
    p = fmt_page(open_deck)
    pick(p)
    p.wait_for_selector("#fmt", state="visible")
    md = "document.querySelector('.slot[data-block=b] .block > .md')"
    top0 = p.evaluate(f"{md}.getBoundingClientRect().top")
    for v in ["center", "right", "justify"]:
        p.click(f"[data-a=align][data-v={v}]")
        until(lambda: style(p, "textAlign") == v)
        assert p.get_attribute(
            f"[data-a=align][data-v={v}]", "aria-pressed"
        ) == "true" and f"align={v}" in save(p, rig)
    p.click("[data-a=valign][data-v=bottom]")
    until(lambda: p.evaluate(f"{md}.getBoundingClientRect().top") > top0 + 5)
    slot = p.evaluate(
        "document.querySelector('.slot[data-block=b]').getBoundingClientRect().bottom"
    )
    assert abs(p.evaluate(f"{md}.getBoundingClientRect().bottom") - slot) < 3
    p.click("[data-a=valign][data-v=middle]")
    until(lambda: "valign=middle" in save(p, rig))
    p.click("[data-a=valign][data-v=middle]")
    until(lambda: "valign" not in save(p, rig))  # the pressed value toggles back to the theme's
    assert abs(p.evaluate(f"{md}.getBoundingClientRect().top") - top0) < 1
    p.dblclick(B)
    p.click("[data-a=align][data-v=left]")  # while editing: applies to the box, commits the text
    until(lambda: "align=left" in save(p, rig))
    assert p.locator("textarea.inline").count() == 0 and p.errors == []


def test_the_image_tab_is_offered_for_the_slide_background_only(open_deck, rig):
    p = fmt_page(open_deck)
    pick(p)
    p.click("#fmt-color")
    assert p.is_visible("#fmt-tabs [data-t=grad]") and p.is_hidden("#fmt-tabs [data-t=img]")
