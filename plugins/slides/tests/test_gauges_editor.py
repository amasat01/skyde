"""The gauges overlay in Edit mode: selected, dragged and resized like an item.

Its look (style and dial size) is set in the format pane.

The oracle is the deck text the host saves (the key's exact written form) and the overlay's DOM
box, never the editor's own arithmetic.
"""

from helpers import centre, click, drag, open_edit, save, stage_box, tab

KEY = "gauges: 10 70 36 6 style=compact size=30"
DECK = f"---\n{KEY}\n---\n# One\n"
SLOT = ".slot.overlay"


def key_of(text):
    """The saved deck's `gauges:` line without the key name, as a list of words."""
    (line,) = [ln for ln in text.splitlines() if ln.startswith("gauges:")]
    return line.removeprefix("gauges:").split()


def float_rect(p):
    """The overlay's box in percent of the stage, measured on the page."""
    sx, sy, sw, sh = stage_box(p)
    b = p.locator(".gauges-float").bounding_box()
    return [(b["x"] - sx) / sw * 100, (b["y"] - sy) / sh * 100, b["width"] / sw * 100]


def test_the_gauges_overlay_is_selected_by_a_click_on_it(open_deck):
    p = open_edit(open_deck, DECK)
    p.wait_for_selector(SLOT)
    x, y = centre(p, SLOT)
    p.mouse.click(x, y)
    assert "sel" in p.get_attribute(SLOT, "class")
    assert p.locator("#fmt-gauges").is_visible()


def test_dragging_the_gauges_overlay_rewrites_only_its_keys_position(open_deck, rig):
    p = open_edit(open_deck, DECK)
    p.wait_for_selector(SLOT)
    drag(p, SLOT, 20, 10)
    p.wait_for_selector("#dirty", state="visible")
    words = key_of(save(p, rig))
    x, y, w, h = map(float, words[:4])
    assert w == 36 and h == 6 and words[4:] == ["style=compact", "size=30"]
    assert x > 10 and y > 70
    shown = float_rect(p)
    assert abs(shown[0] - x) < 0.5 and abs(shown[1] - y) < 0.5


def test_resizing_the_gauges_overlay_rewrites_only_its_keys_width_and_height(open_deck, rig):
    p = open_edit(open_deck, DECK)
    p.wait_for_selector(SLOT)
    p.mouse.click(*centre(p, SLOT))
    drag(p, f"{SLOT} .h[data-c=se]", 10, 5)
    words = key_of(save(p, rig))
    x, y, w, h = map(float, words[:4])
    assert (x, y) == (10, 70) and w > 36 and h > 6 and words[4:] == ["style=compact", "size=30"]
    assert abs(float_rect(p)[2] - w) < 0.5


def test_one_undo_takes_back_a_drag_of_the_gauges_overlay(open_deck, rig):
    p = open_edit(open_deck, DECK)
    p.wait_for_selector(SLOT)
    drag(p, SLOT, 20, 10)
    p.wait_for_selector("#dirty", state="visible")
    p.keyboard.press("ControlOrMeta+z")
    assert key_of(save(p, rig)) == KEY.removeprefix("gauges:").split()


def test_the_pane_sets_the_overlays_style_and_dial_size_in_its_key(open_deck, rig):
    p = open_edit(open_deck, DECK)
    p.wait_for_selector(SLOT)
    p.mouse.click(*centre(p, SLOT))
    p.select_option("#fmt-gauges-style", "full")
    p.wait_for_selector('.gauges-float[data-style="full"]')
    assert key_of(save(p, rig)) == ["10", "70", "36", "6", "style=full", "size=30"]
    p.fill("#fmt-gauges-size", "55")
    p.keyboard.press("Tab")
    p.wait_for_function(
        "getComputedStyle(document.querySelector('.gauges-float'))"
        ".getPropertyValue('--dial') === '55px'"
    )
    assert key_of(save(p, rig)) == ["10", "70", "36", "6", "style=full", "size=55"]
    p.select_option("#fmt-gauges-style", "strip")  # the default style is left out of the key
    p.fill("#fmt-gauges-size", "")
    p.keyboard.press("Tab")
    p.wait_for_selector('.gauges-float[data-style="strip"]')
    assert key_of(save(p, rig)) == ["10", "70", "36", "6"]


def test_insert_gauges_overlay_writes_the_default_key_and_delete_takes_it_away(open_deck, rig):
    p = open_edit(open_deck, "# One\n")
    tab(p, "insert")
    p.click("[data-command='slides.insert-gauges-overlay']")
    p.wait_for_selector(".slide .gauges-float .gauges")
    assert key_of(save(p, rig)) == ["3", "92", "40", "6"]
    assert "sel" in p.get_attribute(SLOT, "class")
    p.keyboard.press("Delete")
    p.wait_for_selector(".gauges-float", state="detached")
    assert "gauges:" not in save(p, rig)
    assert p.errors == []


def test_group_and_duplicate_with_the_overlay_selected_act_on_the_items_only(open_deck, rig):
    blocks = "".join(
        f"::: block {{#{i} x={x} y=20 w=20 h=10}}\n{i}\n:::\n" for i, x in (("a", 10), ("b", 50))
    )
    p = open_edit(open_deck, f"---\n{KEY}\n---\n# One\n\n{blocks}")
    p.wait_for_selector(SLOT)
    click(p, ".slot[data-block=a]")
    click(p, ".slot[data-block=b]", "Shift")
    click(p, SLOT, "Shift")  # the overlay joins the selection by the same gesture as an item
    p.keyboard.press("ControlOrMeta+g")
    p.keyboard.press("ControlOrMeta+d")
    p.wait_for_selector("#dirty", state="visible")
    assert p.locator("#toast").inner_text() == "" and p.errors == []  # no refusal shown
    text = save(p, rig)
    assert key_of(text) == KEY.removeprefix("gauges:").split()
    assert text.count("group=") == 4 and text.count("::: block") == 4
