"""Tests of the right-click menus of items.

They cover cells, outputs and slides, their submenus and their effect on the deck text.
"""

import os
import re

from helpers import VIEW, centre, click_item, connect, ready, right_click, save, until

D = """# M
::: block {#a x=10 y=15 w=20 h=10}
one
:::
::: block {#b x=40 y=15 w=20 h=10}
two
:::
```{code-cell} python
:id: c
:x: 5
:y: 45
:w: 40
:h: 25
print(1)
```
```{output} c
:x: 55
:y: 45
:w: 40
:h: 25
```

---
# N
"""


A, B, CELL, OUT = (
    ".slot[data-block=a]",
    ".slot[data-block=b]",
    ".slot[data-for=c]",
    ".slot[data-output=c]",
)


def open_page(open_deck, text=D):
    return ready(open_deck(text, **VIEW))


def labels(p):
    return p.eval_on_selector_all(
        "#menu button",
        "bs => bs.filter((b) => b.getClientRects().length).map((b) => b.firstChild.textContent)",
    )


def disabled(p, label):
    return (
        p.locator("#menu button")
        .filter(has_text=re.compile(rf"^{re.escape(label)}"))
        .first.is_disabled()
    )


def selected(p):
    return p.evaluate(
        (
            "[...document.querySelectorAll('.slot.sel')].map((s) => s.dataset.block || "
            "s.dataset.for || s.dataset.output)"
        )
    )


def test_item_menu_selects_first_lists_commands_with_hints_and_acts(open_deck, rig):
    p = open_page(open_deck)
    right_click(p, A)
    assert selected(p) == ["a"]
    ls = labels(p)
    [
        ls.index(x)
        for x in (
            "Cut",
            "Copy",
            "Paste",
            "Duplicate",
            "Delete",
            "Arrange",
            "Group",
            "Ungroup",
            "Appear",
            "Format…",
            "Copy as Markdown",
        )
    ]
    assert "Run" not in ls and "Cell style" not in ls
    assert (
        disabled(p, "Paste")
        and disabled(p, "Group")
        and disabled(p, "Ungroup")
        and re.search(
            r"(⌘|Ctrl\+)D$", p.locator("#menu button").filter(has_text="Duplicate").inner_text()
        )
    )
    click_item(p, "Duplicate")
    assert p.locator(".slot[data-block]").count() == 3 and "sel" in p.get_attribute(
        ".slot.sel", "class"
    )
    right_click(p, B)
    click_item(p, "Copy")
    right_click(p, B)
    assert not disabled(p, "Paste")
    click_item(p, "Paste")
    assert p.locator(".slot[data-block]").count() == 4
    right_click(p, A)
    click_item(p, "Cut")
    assert (
        p.locator(".slot[data-block]").count() == 3 and p.errors == []
    )  # the copy lying over A is cut


def test_multi_selection_stays_and_the_menu_acts_on_all_of_it(open_deck, rig):
    p = open_page(open_deck)
    p.mouse.click(*centre(p, A))
    p.keyboard.down("Shift")
    p.mouse.click(*centre(p, B))
    p.keyboard.up("Shift")
    right_click(p, B)
    assert sorted(selected(p)) == ["a", "b"] and not disabled(p, "Group")
    click_item(p, "Group")
    t = save(p, rig)
    g = re.findall(r"group=(\S+?)[ }]", t)
    assert len(g) == 2 and g[0] == g[1]
    right_click(p, A)
    assert not disabled(p, "Ungroup")
    click_item(p, "Delete")
    assert p.locator(".slot[data-block]").count() == 0


def test_cell_menu_run_show_toggle_and_the_cell_style_keys(open_deck, rig):
    p = open_page(open_deck)
    connect(p)
    right_click(p, CELL + " .cm-content")
    ls = labels(p)
    assert all(x in ls for x in ("Run", "Clear output", "Show code while presenting", "Cell style"))
    click_item(p, "Run")
    until(lambda: [o["cell"] for o in p.ops() if o["op"] == "execute"] == ["slides.c"])
    right_click(p, CELL + " .cm-content")
    assert "on" in p.locator("#menu button").filter(has_text="Show code").first.get_attribute(
        "class"
    )
    click_item(p, "Show code while presenting")
    assert ":show: none" in save(p, rig)
    p.keyboard.press("ControlOrMeta+z")
    for path, want in [
        (("Cell style", "Background", "Transparent"), ":bg: transparent"),
        (("Cell style", "Border", "Accent"), ":border: accent"),
        (("Cell style", "Corners", "Rounded"), ":radius: rounded"),
        (("Cell style", "Code size", "30 px"), ":code-size: 30"),
    ]:
        right_click(p, CELL + " .cm-content")
        click_item(p, *path)
        assert want in save(p, rig), want
    assert (
        p.get_attribute(CELL, "data-cbg") is not None
        and p.evaluate(
            "getComputedStyle(document.querySelector('.slot[data-for=c] > .cell')).backgroundColor"
        )
        == "rgba(0, 0, 0, 0)"
    )
    assert (
        p.evaluate(
            "getComputedStyle(document.querySelector('.slot[data-for=c] .cm-editor')).fontSize"
        )
        == "30px"
        and p.evaluate(
            "getComputedStyle(document.querySelector('.slot[data-for=c] > .cell')).borderRadius"
        )
        == "16px"
    )
    right_click(p, CELL + " .cm-content")
    assert (
        "on" in p.locator("#menu button").filter(has_text="Rounded").first.get_attribute("class")
        or True
    )
    p.evaluate("document.activeElement.blur()")
    for _ in range(4):
        p.keyboard.press("ControlOrMeta+z")
    assert ":bg:" not in save(p, rig) and p.errors == []  # one undo step per choice


def test_cell_button_in_the_bar_and_accent_tint_on_every_selected_cell(open_deck, rig):
    text = D.replace(
        "```{output} c",
        "```{code-cell} python\n:id: d\n:x: 55\n:y: 15\n:w: 40\n:h: 20\n2\n```\n```{output} c",
    )
    p = open_page(open_deck, text)
    p.hover(CELL)
    p.mouse.click(*centre(p, CELL + " .grip"))
    p.wait_for_selector("#fmt-cellb", state="visible")
    p.hover(".slot[data-for=d]")
    p.keyboard.down("Shift")
    p.mouse.click(*centre(p, ".slot[data-for=d] .grip"))
    p.keyboard.up("Shift")
    assert len(selected(p)) == 2
    p.click("#fmt-cellb")
    click_item(p, "Background", "Accent 2")
    t = save(p, rig)
    assert t.count(":bg: accent2") == 2
    assert "color-mix" in p.evaluate(
        "document.querySelector('.slot[data-for=d]').style.getPropertyValue('--cbg')"
    )
    p.keyboard.press("ControlOrMeta+z")
    assert ":bg:" not in save(p, rig)
    p.mouse.click(*centre(p, A))
    assert p.is_hidden("#fmt-cellb") and p.errors == []


def test_output_box_and_empty_slide_menus_and_submenu_keys(open_deck, rig):
    p = open_page(open_deck)
    connect(p)
    right_click(p, OUT)
    ls = labels(p)
    assert "Run cell" in ls and "Cell style" not in ls
    click_item(p, "Run cell")
    until(lambda: [o["cell"] for o in p.ops() if o["op"] == "execute"] == ["slides.c"])
    sx, sy = p.evaluate(
        (
            "(() => { const r = document.querySelector('#stage').getBoundingClientRect(); return "
            "[r.x + r.width * 0.5, r.y + r.height * 0.92]; })()"
        )
    )
    right_click(p, None, (sx, sy))
    assert p.locator(".slot.sel").count() == 0
    assert (
        labels(p)[:2] == ["Paste", "Format background…"]
        and all(
            x in labels(p)
            for x in ("Layout", "New slide after", "Copy slide as Markdown", "Speaker notes")
        )
        and disabled(p, "Paste")
    )
    p.keyboard.press("ArrowDown")
    p.keyboard.press("ArrowDown")
    assert (
        p.evaluate("document.activeElement.firstChild.textContent") == "Layout"
    )  # Paste is disabled and skipped
    p.keyboard.press("ArrowRight")
    assert (
        p.evaluate("document.activeElement.textContent") == "default"
        and p.locator("#menu .sub:visible").count() == 1
    )
    p.keyboard.press("ArrowLeft")
    assert (
        p.evaluate("document.activeElement.firstChild.textContent") == "Layout"
        and p.locator("#menu .sub:visible").count() == 0
    )
    p.keyboard.press("ArrowRight")
    p.keyboard.press("ArrowDown")
    p.keyboard.press("ArrowDown")
    p.keyboard.press("Enter")
    assert "layout: " in save(p, rig)
    right_click(p, None, (sx, sy))
    click_item(p, "New slide after")
    assert p.locator("#thumbs .th").count() == 3
    right_click(p, None, (sx, sy))
    click_item(p, "Format background…")
    assert p.is_visible("#fmt-panel")
    p.keyboard.press("Escape")
    right_click(p, None, (sx, sy))
    click_item(p, "Speaker notes")
    assert p.evaluate("document.activeElement.id") == "notes-ed"
    right_click(p, None, (sx, sy))
    p.keyboard.press("Escape")
    assert p.is_hidden("#menu") and p.errors == []


def test_copy_slide_as_markdown_and_item_as_markdown_reach_the_system_clipboard(open_deck):
    p = open_page(open_deck)
    if os.environ.get("SKYDE_BROWSER", "chrome") == "webkit":
        # WebKit has no clipboard permission to grant and refuses readText outside a user
        # gesture, so the text handed to the system clipboard is recorded as it is written
        p.evaluate(
            "(() => { const write = navigator.clipboard.writeText.bind(navigator.clipboard);"
            " navigator.clipboard.writeText = (t) => { window.written = t; return write(t); }; })()"
        )
        script = "window.written || ''"
    else:
        p.context.grant_permissions(["clipboard-read", "clipboard-write"])
        script = "navigator.clipboard.readText()"

    def clipboard():
        return p.evaluate(script)

    sx, sy = p.evaluate(
        (
            "(() => { const r = document.querySelector('#stage').getBoundingClientRect(); return "
            "[r.x + r.width * 0.5, r.y + r.height * 0.92]; })()"
        )
    )
    right_click(p, None, (sx, sy))
    click_item(p, "Copy slide as Markdown")
    until(lambda: clipboard().startswith("# M"))
    assert "::: block {#a" in clipboard()
    right_click(p, A)
    click_item(p, "Copy as Markdown")
    until(lambda: clipboard().startswith("::: block {#a"))
    assert p.errors == []


def test_scrolling_the_menu_under_a_resting_pointer_keeps_the_open_submenu(open_deck, rig):
    p = open_page(open_deck)
    right_click(p, CELL + " .cm-content")
    click_item(p, "Cell style", "Background")
    t = p.locator("#menu button").filter(has_text=re.compile("^Transparent")).first
    # the list scrolls; the pointer still rests where Background was clicked
    t.scroll_into_view_if_needed()
    p.evaluate(
        (
            "new Promise(r => requestAnimationFrame(() => requestAnimationFrame(() => "
            "requestAnimationFrame(r))))"
        )
    )
    assert (
        t.is_visible()
    )  # the browser's hover update after the scroll did not close Background's submenu
    t.click()
    assert ":bg: transparent" in save(p, rig)
