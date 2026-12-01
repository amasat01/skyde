"""Nested groups and the pasteboard area around the slide."""

import re

from helpers import VIEW, centre, ready, save, selected_blocks, stage_box, tab, until

PRES = "document.querySelector('.deck-root').classList.contains('presenting')"


GRP = """# G
::: block {#a x=5 y=40 w=15 h=10 group=o/i}
A
:::
::: block {#b x=25 y=40 w=15 h=10 group=o/i}
B
:::
::: block {#c x=45 y=40 w=15 h=10 group=o}
C
:::
::: block {#d x=65 y=40 w=15 h=10}
D
:::
"""


PB = """# P
::: block {#in x=10 y=40 w=20 h=10}
inside
:::
::: block {#out x=-20 y=40 w=15 h=10}
outside
:::
"""


def clicking(p, k):
    x, y = centre(p, f".slot[data-block={k}]")
    p.mouse.click(x, y)


FULL = (
    "(() => { const v = document.querySelector('#viewport'), s = "
    "document.querySelector('#stage').getBoundingClientRect(); return [s.width, "
    "Math.min(v.clientWidth / 1920, v.clientHeight / 1080) * 1920, "
    "document.querySelector('.deck-root').classList.contains('pb')]; })()"
)


def test_nested_groups_click_goes_deeper_group_nests_ungroup_one_level(open_deck, rig):
    p = ready(open_deck(GRP, **VIEW))
    clicking(p, "a")
    assert selected_blocks(p) == ["a", "b", "c"]  # the outermost group
    clicking(p, "a")
    assert sorted(selected_blocks(p)) == ["a", "b"]
    clicking(p, "a")
    assert selected_blocks(p) == ["a"]
    clicking(p, "d")
    p.keyboard.down("Shift")
    clicking(p, "a")
    p.keyboard.up("Shift")
    assert sorted(selected_blocks(p)) == ["a", "b", "c", "d"]
    p.keyboard.press("ControlOrMeta+g")
    t = save(p, rig)

    gs = dict(re.findall(r"\{#(\w) [^}]*?group=(\S+?)[ }]", t))
    assert (
        gs["a"].endswith("/o/i")
        and gs["c"].endswith("/o")
        and "/" not in gs["d"]
        and gs["d"] == gs["a"].split("/")[0]
    )
    p.keyboard.press("ControlOrMeta+Shift+g")
    t = save(p, rig)
    assert "group=o/i" in t and "group=o}" in t and "#d x=65 y=40 w=15 h=10}" in t


def test_pasteboard_items_are_dimmed_draggable_and_never_drawn_otherwise(open_deck, rig):
    p = ready(open_deck(PB, **VIEW))
    sx, sy, sw, sh = stage_box(p)
    assert (
        p.evaluate("getComputedStyle(document.querySelector('.slot[data-block=out]')).opacity")
        == "0.4"
    )
    assert p.evaluate(
        (
            "(() => { const r = "
            "document.querySelector('.slot[data-block=out]').getBoundingClientRect(), s = "
            "document.querySelector('#stage').getBoundingClientRect(); return r.right < s.left && "
            "r.left > 0; })()"
        )
    )  # in the margin, on screen
    assert (
        p.evaluate(
            (
                "document.querySelector('#viewport').clientWidth / "
                "document.querySelector('#stage').getBoundingClientRect().width"
            )
        )
        > 1.4
    )
    p.evaluate("localStorage.setItem('skyde.plugin.slides.pasteboard', 'off')")
    x, y = centre(p, ".slot[data-block=out]")
    p.mouse.move(x, y)
    p.mouse.down()
    p.mouse.move(x + sw * 0.5, y, steps=8)
    p.mouse.up()
    t = save(p, rig)
    assert "#out x=-20" not in t and "#out x=" in t
    p.keyboard.press("ControlOrMeta+z")
    p.keyboard.press("F5")
    p.wait_for_function(PRES)
    assert (
        p.evaluate("getComputedStyle(document.querySelector('.slot[data-block=out]')).display")
        == "none"
        and p.evaluate("getComputedStyle(document.querySelector('.slot[data-block=in]')).display")
        != "none"
    )


EDGE = 2  # px the fit leaves so the slide's 1 px edge line stays visible


def test_stage_fills_the_viewport_unless_the_pasteboard_is_wanted(open_deck, rig):
    p = ready(open_deck(GRP, **VIEW))
    w, full, pb = p.evaluate(FULL)
    assert (
        abs(w - full) <= EDGE and not pb
    )  # no off-slide item: the whole viewport, less the 1 px edge's room
    x, y = centre(p, ".slot[data-block=d]")
    p.mouse.move(x, y)
    p.mouse.down()
    p.mouse.move(x + 30, y + 10, steps=4)
    w, full, pb = p.evaluate(FULL)
    assert abs(w - full) <= EDGE and not pb  # a drag never shrinks the stage
    p.mouse.up()
    w, full, pb = p.evaluate(FULL)
    assert abs(w - full) <= EDGE and not pb
    p.keyboard.press("Shift+P")
    until(lambda: p.evaluate(FULL)[2])
    w, full, pb = p.evaluate(FULL)
    assert w < full * 0.7  # toggled
    assert p.evaluate("localStorage.getItem('skyde.plugin.slides.pasteboard')") == "on"
    assert (
        tab(p, "view").get_attribute("[data-command='slides.pasteboard']", "aria-pressed") == "true"
    )
    p.click("[data-command='slides.pasteboard']")
    until(lambda: not p.evaluate(FULL)[2])
    assert (
        abs(p.evaluate(FULL)[0] - full) <= EDGE
        and p.evaluate("localStorage.getItem('skyde.plugin.slides.pasteboard')") == "off"
    )
