"""Selecting blocks and arranging them: z-order, align, distribute and group selection."""

import re

from helpers import (
    VIEW,
    centre,
    click,
    drag,
    near,
    pos,
    ready,
    save,
    selected_blocks,
    stage_box,
    style,
    tab,
)

D = """# A
::: block {#a x=10 y=10 w=20 h=10}
one
:::
::: block {#b x=40 y=30 w=20 h=10}
two
:::
::: block {#c x=70 y=60 w=20 h=10}
three
:::

---

# B
::: block {#z x=10 y=10 w=20 h=10}
zed
:::
<!-- hello -->
"""


A, Bb, C = ".slot[data-block=a]", ".slot[data-block=b]", ".slot[data-block=c]"


def open_page(open_deck, text=D):
    return ready(open_deck(text, **VIEW))


def menu(p, which, label):
    p.click(f"#fmt [data-m={which}]")
    p.click(f"#menu button:text-is('{label}')")


def all3(p):
    click(p, A)
    click(p, Bb, "Shift")
    click(p, C, "Shift")


def test_shift_click_toggles_marquee_selects_and_multi_box_moves_all(open_deck, rig):
    p = open_page(open_deck)
    click(p, A)
    click(p, Bb, "Shift")
    assert selected_blocks(p) == ["a", "b"] and p.locator(".multi").count() == 1
    click(p, Bb, "Shift")
    assert selected_blocks(p) == ["a"] and p.locator(".multi").count() == 0
    sx, sy, sw, sh = stage_box(p)
    p.mouse.move(sx + sw * 0.05, sy + sh * 0.05)
    p.mouse.down()
    p.mouse.move(sx + sw * 0.95, sy + sh * 0.95, steps=5)
    assert p.locator(".marquee").count() == 1
    p.mouse.up()
    assert sorted(selected_blocks(p)) == ["a", "b", "c"] and p.locator(".marquee").count() == 0
    drag(p, Bb, 5, 5)
    assert (
        # the group's left edge snaps 0.3 to an edge of the title box
        near(style(p, A, "left"), 15.3)
        and near(style(p, C, "left"), 75.3)
        and near(style(p, Bb, "top"), 35)
    )
    x, y = centre(p, ".multi .h[data-c=se]")
    p.mouse.move(x, y)
    p.mouse.down()
    p.mouse.move(x - sw * 0.1, y, steps=4)
    p.mouse.up()
    assert pos(p, A)[2] < 20 and pos(p, C)[0] < 75  # members scale with the box
    p.keyboard.press("ArrowRight")
    p.keyboard.press("Delete")
    assert (
        p.locator(".slot[data-block]").count() == 0 and "block" not in save(p, rig).split("---")[0]
    )
    assert p.errors == []


def test_copy_paste_cut_duplicate(open_deck, rig):
    p = open_page(open_deck)
    click(p, A)
    p.keyboard.press("ControlOrMeta+d")
    assert (
        p.locator(".slot[data-block]").count() == 4
        and len(selected_blocks(p)) == 1
        and selected_blocks(p)[0] != "a"
    )
    new = selected_blocks(p)[0]
    assert near(style(p, f".slot[data-block={new}]", "left"), 12) and near(
        style(p, f".slot[data-block={new}]", "top"), 12
    )
    p.keyboard.press("ControlOrMeta+x")
    assert p.locator(".slot[data-block]").count() == 3
    p.keyboard.press("ArrowRight")  # selection is gone: arrows navigate
    p.wait_for_function("document.querySelector('#pos')?.textContent === '2/2'")
    p.keyboard.press("ControlOrMeta+v")
    assert p.locator(".slot[data-block]").count() == 2
    t = save(p, rig)
    assert (
        t.count("one") == 2
        and t.split("---")[1].count("one") == 1
        and len(set(re.findall(r"#([\w-]+)", t))) == 5
    )
    p.keyboard.press("ControlOrMeta+z")
    assert p.locator(".slot[data-block]").count() == 1
    assert p.errors == []


def test_arrange_menu_order_align_distribute(open_deck, rig):
    p = open_page(open_deck)
    click(p, A)
    p.wait_for_selector("#fmt", state="visible")
    menu(p, "arr", "Bring to front")
    t = save(p, rig)
    assert re.search(r"#a [^}]*z=3", t) and "z=1" in t and "z=2" in t
    menu(p, "arr", "Align right")
    assert near(style(p, A, "left"), 80)  # one item: to the slide
    p.keyboard.press("ControlOrMeta+z")
    assert near(style(p, A, "left"), 10)
    all3(p)
    menu(p, "arr", "Align top")
    assert all(near(style(p, s, "top"), 10) for s in (A, Bb, C))
    click(p, Bb)
    [p.keyboard.press("Shift+ArrowRight") for _ in range(5)]
    assert near(style(p, Bb, "left"), 45)
    all3(p)
    menu(p, "arr", "Distribute horizontally")
    assert near(style(p, Bb, "left"), 40)
    p.click("#fmt [data-m=arr]")
    assert p.is_disabled("#menu button:text-is('Group')") is False
    p.keyboard.press("Escape")
    assert p.is_hidden("#menu")
    p.keyboard.press("ControlOrMeta+z")
    assert near(style(p, Bb, "left"), 45)
    assert p.errors == []


def test_group_ungroup_and_select_whole_then_single(open_deck, rig):
    p = open_page(open_deck)
    click(p, A)
    click(p, Bb, "Shift")
    p.keyboard.press("ControlOrMeta+g")
    t = save(p, rig)
    g = re.findall(r"group=(\S+?)[ }]", t)
    assert len(g) == 2 and g[0] == g[1]
    p.keyboard.press("Escape")
    click(p, A)
    assert selected_blocks(p) == ["a", "b"]
    drag(p, A, 5, 0)
    assert near(style(p, Bb, "left"), 45)
    click(p, Bb)
    assert selected_blocks(p) == ["b"]  # second click: the member alone
    click(p, C)
    click(p, A)
    assert selected_blocks(p) == ["a", "b"]
    p.keyboard.press("ControlOrMeta+Shift+g")
    assert "group=" not in save(p, rig)
    assert p.errors == []


def test_appear_menu_writes_step_and_build(open_deck, rig):
    p = open_page(open_deck)
    click(p, A)
    menu(p, "app", "On click 1")
    assert "{#a x=10 y=10 w=20 h=10 step=1}" in save(p, rig)
    click(p, Bb)
    p.click("#fmt [data-m=app]")
    assert (
        p.locator("#menu > button").count() == 8
    )  # with the slide, click 1, click 2, items, Effect, Emphasis, show code, fade in
    p.click("#menu button:text-is('On click 2')")
    menu(p, "app", "Items one by one")
    t = save(p, rig)
    assert "step=2 build=items" in t
    menu(p, "app", "With the slide")
    assert "step=2" not in save(p, rig) and "build" not in save(p, rig)


def test_notes_pane_commits_on_blur_in_one_undo_step(open_deck, rig):
    p = open_page(open_deck)
    assert (
        p.get_attribute("#notes-ed", "placeholder") == "Click to add speaker notes"
        and p.input_value("#notes-ed") == ""
    )
    p.fill("#notes-ed", "first note\nline 2")
    p.locator("#notes-ed").blur()
    t = save(p, rig)
    assert "<!--\nfirst note\nline 2\n-->" in t
    p.click("#thumbs .th:nth-child(2)")
    p.wait_for_function("document.querySelector('#pos')?.textContent === '2/2'")
    assert p.input_value("#notes-ed") == "hello"
    tab(p, "view").click("[data-command='slides.notes']")
    assert p.is_hidden("#notes-ed")
    p.click("[data-command='slides.notes']")
    assert p.is_visible("#notes-ed")
    p.click("#thumbs .th:nth-child(1)")
    p.wait_for_function("document.querySelector('#pos')?.textContent === '1/2'")
    assert p.input_value("#notes-ed").startswith("first")
    p.fill("#notes-ed", "")
    p.locator("#notes-ed").blur()
    assert "first note" not in save(p, rig)
    p.keyboard.press("ControlOrMeta+z")
    assert "first note" in save(p, rig) and p.errors == []


def test_slide_panel_right_click_menu(open_deck, rig):
    p = open_page(open_deck)
    th = "#thumbs .th:nth-child(1)"
    p.click(th, button="right")
    assert p.is_disabled("#menu button:text-is('Move up')") and p.is_enabled(
        "#menu button:text-is('Move down')"
    )
    p.click("#menu button:text-is('Move down')")
    assert re.findall(r"^# (\w+)", save(p, rig), re.M) == ["B", "A"]
    p.click("#thumbs .th:nth-child(2)", button="right")
    p.click("#menu button:text-is('Duplicate')")
    assert p.locator("#thumbs .th").count() == 3
    p.click("#thumbs .th:nth-child(1)", button="right")
    p.click("#menu button:text-is('New slide after')")
    assert p.locator("#thumbs .th").count() == 4
    p.click("#thumbs .th:nth-child(2)", button="right")
    p.click("#menu button:has-text('Layout')")
    p.click("#menu .sub button:text-is('title')")
    assert "layout: title" in save(p, rig)
    p.click("#thumbs .th:nth-child(2)", button="right")
    p.click("#menu button:text-is('Delete')")
    p.wait_for_function("document.querySelectorAll('#thumbs .th').length === 3")  # after the ask
    assert p.errors == []
