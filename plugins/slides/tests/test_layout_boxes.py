"""Layout boxes: the pieces a layout places are boxes that edit inline, move, resize and reset.

Every oracle is outside the code under test: the deck text read back from the save, and the
geometry the browser reports for the boxes.
"""

import base64
import json
import re

from helpers import (
    centre,
    click_item,
    drag,
    export_row,
    open_edit,
    right_click,
    save,
    stage_box,
    until,
)
from pictures import png_bytes

PICTURE = "data:image/png;base64," + base64.b64encode(png_bytes(200, 100)).decode()

# slide 1: the default layout; slide 2: two columns; slide 3: the title layout with a subtitle
DECK = f"""# Plain

Body *one*

Second line

![]({PICTURE})

---
layout: two-cols
---
# Columns

::left::

Left *one*

::right::

Right two

---
layout: title
---
# Big title

Sub line
"""
FIRST = "#thumbs .th:nth-child({})"
BOX = ".lbox[data-iid='box:{}']"


def go(p, n):
    """Show slide `n` (1-based) of the deck."""
    p.click(FIRST.format(n))
    p.wait_for_function(f"document.querySelector('#pos')?.textContent.startsWith('{n}/')")


def unit_rect(p, role):
    """The [x, y, w, h] in percent of the stage of the element that holds the box `role`."""
    sx, sy, sw, sh = stage_box(p)
    r = p.evaluate(
        "r => { const b = document.querySelector(`#stage [data-box='${r}']`)"
        ".getBoundingClientRect(); return [b.x, b.y, b.width, b.height]; }",
        role,
    )
    return [(r[0] - sx) / sw * 100, (r[1] - sy) / sh * 100, r[2] / sw * 100, r[3] / sh * 100]


def boxes_line(text):
    """The `boxes:` front matter values of a deck text as {role: [x, y, w, h]}, empty without."""
    m = re.search(r"^boxes: \{(.*)\}$", text, re.M)
    pairs = re.findall(r"([a-z]+): ([-\d. ]+?)(?:,|$)", m.group(1)) if m else []
    return {role: [float(v) for v in nums.split()] for role, nums in pairs}


def test_a_body_box_is_edited_inline_and_only_its_region_text_changes(open_deck, rig):
    p = open_edit(open_deck, DECK)
    p.dblclick("#stage .slide p")
    picture = f"![]({PICTURE})"  # a flow picture is part of its region's text
    assert p.input_value("textarea.inline") == f"Body *one*\n\nSecond line\n\n{picture}"
    p.fill("textarea.inline", f"Body **two**\n\n{picture}")
    p.keyboard.press("Enter")
    assert p.locator("textarea.inline").count() == 0 and p.locator("#stage .slide strong").count()
    assert save(p, rig) == DECK.replace("Body *one*\n\nSecond line", "Body **two**")
    p.dblclick("#stage .slide p")
    p.fill("textarea.inline", "never kept")
    p.keyboard.press("Escape")  # Esc cancels
    assert p.locator("textarea.inline").count() == 0 and "never kept" not in save(p, rig)


def test_the_title_slides_subtitle_is_a_box_that_edits_and_moves(open_deck, rig):
    p = open_edit(open_deck, DECK)
    go(p, 3)
    p.dblclick("#stage .slide p")
    p.fill("textarea.inline", "Other sub")
    p.keyboard.press("Enter")
    drag(p, "#stage .slide p", 8, 10)
    boxes = boxes_line(save(p, rig))
    assert list(boxes) == ["body"]
    # the page draws the subtitle where the deck says it is
    until(lambda: p.locator("#stage .body-box").count() == 1)
    got = unit_rect(p, "body")
    assert all(abs(g - w) < 0.3 for g, w in zip(got, boxes["body"], strict=True))
    assert "# Big title\n\nOther sub\n" in rig.saved[-1]["text"]


def test_moving_a_column_writes_its_place_in_the_front_matter_and_undo_removes_it(open_deck, rig):
    p = open_edit(open_deck, DECK)
    go(p, 2)
    before = unit_rect(p, "left")
    drag(p, "#stage .region[data-region=left] p", 6, 8)
    text = save(p, rig)
    boxes = boxes_line(text)
    assert list(boxes) == ["left"]
    assert (
        abs(boxes["left"][0] - before[0] - 6) < 1.1 and abs(boxes["left"][1] - before[1] - 8) < 1.1
    )
    # one key in the slide's own front matter, nothing in the Markdown body
    assert re.sub(r"boxes: .*\n", "", text, count=1) == DECK
    p.keyboard.press("ControlOrMeta+z")
    assert save(p, rig) == DECK


def test_reset_to_layout_removes_the_boxs_place(open_deck, rig):
    p = open_edit(open_deck, DECK)
    go(p, 2)
    drag(p, "#stage .region[data-region=left] p", 6, 8)
    assert "boxes:" in save(p, rig)
    right_click(p, "#stage [data-box=left] p")
    click_item(p, "Reset to layout")
    assert save(p, rig) == DECK  # the entry and, being empty, the key are gone
    assert p.errors == []


def test_a_flow_picture_dragged_out_becomes_a_block_at_the_drop_place_in_one_undo_step(
    open_deck, rig
):
    p = open_edit(open_deck, DECK)
    sx, sy, sw, sh = stage_box(p)
    x, y, w, h = p.evaluate(
        "(() => { const b = document.querySelector('#stage .md img').getBoundingClientRect();"
        " return [b.x, b.y, b.width, b.height]; })()"
    )
    drag(p, "#stage .md img", 0, 0, up=False)  # press on the picture, then drag it
    p.mouse.move(x + w / 2 + sw * 0.2, y + h / 2 + sh * 0.1, steps=6)
    p.mouse.up()
    text = save(p, rig)
    block = re.search(
        r"::: block \{#(\S+) x=(\S+) y=(\S+) w=(\S+) h=(\S+)\}\n(!\[\]\(.*\))\n:::", text
    )
    assert block and block.group(6) == f"![]({PICTURE})"
    # the picture left the region text, and landed where it was dropped (the snapper may move it by
    # its threshold of one percent)
    assert text.count(PICTURE) == 1 and text.index("Second line") < text.index("::: block")
    want = [(x - sx) / sw * 100 + 20, (y - sy) / sh * 100 + 10]
    assert abs(float(block.group(2)) - want[0]) < 1.1 and abs(float(block.group(3)) - want[1]) < 1.1
    p.keyboard.press("ControlOrMeta+z")  # one step brings the picture back
    assert save(p, rig) == DECK


def test_hovering_a_border_shows_the_move_grip_and_dragging_it_moves_the_box(open_deck, rig):
    p = open_edit(open_deck, DECK)
    go(p, 2)
    box = BOX.format("left")
    p.wait_for_selector(box, state="attached")
    x, y, w, h = p.evaluate(
        "s => { const b = document.querySelector(s).getBoundingClientRect();"
        " return [b.x, b.y, b.width, b.height]; }",
        box,
    )
    p.mouse.move(x + 1, y + h / 2)  # on the border
    grip = f"{box} > .grip"
    p.wait_for_selector(grip, state="visible")
    assert p.evaluate("s => getComputedStyle(document.querySelector(s)).cursor", box) == "move"
    before = unit_rect(p, "left")
    drag(p, grip, 5, 6)
    moved = boxes_line(save(p, rig))["left"]
    assert abs(moved[0] - before[0] - 5) < 1.1 and abs(moved[1] - before[1] - 6) < 1.1
    # handles resize: the corner of the selected box grows its width
    gx, gy = centre(p, f"{box} > .h[data-c=se]")
    p.mouse.move(gx, gy)
    p.mouse.down()
    p.mouse.move(gx + sw_pct(p, 8), gy, steps=6)
    p.mouse.up()
    assert boxes_line(save(p, rig))["left"][2] > moved[2] + 5


def sw_pct(p, pct):
    """`pct` percent of the stage width in pixels."""
    return stage_box(p)[2] * pct / 100


def test_the_pptx_post_carries_each_slides_layout_and_item_roles_at_their_stage_places(
    open_deck,
):
    deck = "# Plain\n\nBody\n\n---\nlayout: two-cols\nboxes: {left: 8 22 40 60}\n---\n# Cols\n\n"
    deck += "::left::\n\nL\n\n::right::\n\nR\n\n::: block {#free x=10 y=10 w=20 h=10}\nfree\n:::\n"
    p = open_edit(open_deck, deck)
    with p.expect_request(lambda r: r.method == "POST" and "export" in r.url) as request:
        export_row(p, "pptx")
    first, second = json.loads(request.value.post_data)["spec"]["slides"]
    assert first["layout"] == "default"
    assert [(i["role"], i["text"]) for i in first["items"]] == [
        ("title", "# Plain"),
        ("body", "Body"),
    ]
    # the title and the body share one box on the stage: the body's place starts below the title
    title, body = (i["stage"] for i in first["items"])
    assert body["y"] >= title["y"] + title["h"], (title, body)
    assert second["layout"] == "two-cols"
    roles = [(i["text"].strip(), i.get("role")) for i in second["items"]]
    assert roles == [("# Cols", "title"), ("L", "left"), ("R", "right"), ("free", None)]
    # the box the deck moved travels as the place the stage shows it at (the oracle: the stage)
    p.keyboard.press("ArrowRight")
    p.wait_for_function("document.querySelector('#pos')?.textContent.startsWith('2/')")
    shown, left = unit_rect(p, "left"), second["items"][1]["stage"]
    assert all(abs(left[k] - v) <= 0.5 for k, v in zip("xywh", shown, strict=True)), (left, shown)


def test_a_block_dragged_near_a_box_snaps_to_its_edge(open_deck):
    deck = "# Plain\n\nBody text\n\n::: block {#b x=70 y=70 w=10 h=10}\nB\n:::\n"
    p = open_edit(open_deck, deck)
    sx, sy, sw, sh = stage_box(p)
    edge = unit_rect(p, "title")[1] + unit_rect(p, "title")[3]  # the title box's bottom, in percent
    block = ".slot[data-block=b]"
    x, y = centre(p, block)
    p.mouse.move(x, y)
    p.mouse.down()
    # drop the block's top 0.6 percent below the title's bottom edge: within the snap threshold
    p.mouse.move(x - sw * 0.2, y + sh * (edge + 0.6 - 70) / 100 - 0.0, steps=6)
    top = float(p.evaluate("s => document.querySelector(s).style.top", block).rstrip("%"))
    p.mouse.up()
    assert abs(top - edge) < 0.15 + 100 / sh  # the pixel a WebKit pointer cannot resolve
