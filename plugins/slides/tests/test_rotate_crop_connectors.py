"""Rotation, picture crop, connectors and resizing of rotated items."""

import os
import re
import struct
import zlib

from helpers import (
    VIEW,
    centre,
    click,
    click_item,
    pointer_step,
    ready,
    right_click,
    save,
    stage_box,
    tab,
    until,
)

DECK = """# E
::: block {#a x=10 y=40 w=20 h=12}
alpha
:::
::: block {#b x=60 y=40 w=20 h=12}
beta
:::
"""


A, B = ".slot[data-block=a]", ".slot[data-block=b]"


def make_png(path, w=240, h=160):
    """A small real picture: a colour gradient with a white grid, so a crop shows."""
    rows = b"".join(
        b"\0"
        + b"".join(
            bytes(
                (255, 255, 255)
                if x % 40 == 0 or y % 40 == 0
                else (40 + x * 200 // w, 90 + y * 120 // h, 200 - x * 150 // w)
            )
            for x in range(w)
        )
        for y in range(h)
    )

    def chunk(k, d):
        return struct.pack(">I", len(d)) + k + d + struct.pack(">I", zlib.crc32(k + d))

    with open(path, "wb") as f:
        f.write(
            b"\x89PNG\r\n\x1a\n"
            + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(rows))
            + chunk(b"IEND", b"")
        )


def open_page(open_deck, text=DECK):
    return ready(open_deck(text, **VIEW))


def test_rotate_handle_snaps_and_keeps_the_stored_rect(open_deck, rig):
    p = open_page(open_deck)
    click(p, A)
    box = p.evaluate(
        (
            "(() => { const r = "
            "document.querySelector('.slot[data-block=a]').getBoundingClientRect(); return [r.x + "
            "r.width / 2, r.y + r.height / 2]; })()"
        )
    )
    hx, hy = centre(p, f"{A} .pt[data-p=rot]")
    p.mouse.move(hx, hy)
    p.mouse.down()
    p.mouse.move(box[0] + 200, box[1], steps=5)
    p.mouse.up()  # to the right of the centre: 90 degrees
    t = save(p, rig)
    assert (
        "rotate=90" in t
        and "x=10 y=40 w=20 h=12" in t
        and p.evaluate(f"document.querySelector('{A}').style.rotate") == "90deg"
    )
    until(lambda: p.locator(f"{A}.sel .pt[data-p=rot]").count() == 1)
    hx, hy = centre(p, f"{A} .pt[data-p=rot]")
    p.mouse.move(hx, hy)
    p.mouse.down()
    p.keyboard.down("Shift")
    p.mouse.move(box[0] + 100, box[1] - 90, steps=5)
    p.mouse.up()
    p.keyboard.up("Shift")  # about 48 degrees: snaps to 45
    assert "rotate=45" in save(p, rig)
    p.mouse.click(*centre(p, A))
    assert p.locator(".slot.sel").count() == 1  # hit-testing on the rotated item
    p.keyboard.press("Delete")
    assert p.locator(A).count() == 0


def test_crop_mode_side_handle_cuts_the_picture_and_resizes_the_box(open_deck, rig):
    os.makedirs(rig.dir.name, exist_ok=True)
    make_png(os.path.join(os.path.dirname(rig.path), "fig.png"))
    p = open_page(open_deck, "# I\n::: block {#pic x=10 y=30 w=40 h=30}\n![](fig.png)\n:::\n")
    p.wait_for_function(
        (
            "document.querySelector('.slot[data-block=pic] img')?.complete && "
            "document.querySelector('.slot[data-block=pic] img').naturalWidth > 0"
        )
    )
    x, y = centre(p, ".slot[data-block=pic]")
    p.mouse.dblclick(x, y)
    p.wait_for_selector(".slot[data-block=pic] .pt[data-p=cl]")
    sx, sy, sw, sh = stage_box(p)
    hx, hy = centre(p, ".slot[data-block=pic] .pt[data-p=cl]")
    p.mouse.move(hx, hy)
    p.mouse.down()
    p.mouse.move(hx + sw * 0.10, hy, steps=5)
    p.mouse.up()
    t = save(p, rig)
    # a drag of 10% of the stage cuts 25% of a 40%-wide picture; a pointer that resolves only
    # whole pixels (WebKit) may be one pixel short, which is 100/40 times that pixel in percent
    slack = 1e-9 + pointer_step(p) * 100 / 40
    cut, box = (
        re.search(r"crop=([\d.]+),0,0,0", t),
        re.search(r"#pic x=([\d.]+) y=30 w=([\d.]+)", t),
    )
    assert cut and box and abs(float(cut[1]) - 25) <= slack
    assert abs(float(box[1]) - 20) <= slack and abs(float(box[2]) - 30) <= slack
    assert p.evaluate(
        "document.querySelector('.slot[data-block=pic] img').style.objectViewBox"
    ) == (f"inset(0% 0% 0% {cut[1]}%)")
    p.keyboard.press("Enter")
    assert p.locator(".pt[data-p=cl]").count() == 0
    p.mouse.dblclick(*centre(p, ".slot[data-block=pic]"))
    hx, hy = centre(p, ".slot[data-block=pic] .pt[data-p=cl]")
    p.mouse.move(hx, hy)
    p.mouse.down()
    # a little past the 10% that undoes the cut: the page stops the edge where the crop is gone,
    # so a pointer resolving whole pixels only (WebKit) still removes the whole crop
    p.mouse.move(hx - sw * 0.12, hy, steps=5)
    p.mouse.up()
    t = save(p, rig)
    # dragged back out: the crop is gone, the box is as it was; the crop of the first drag is
    # stored to 0.1 (24.9 where the pixels cut 24.96), so its undo may leave the box 0.1 off
    box = re.search(r"#pic x=([\d.]+) y=30 w=([\d.]+)", t)
    assert "crop=" not in t and box
    assert abs(float(box[1]) - 10) <= slack and abs(float(box[2]) - 40) <= slack
    p.keyboard.press("Escape")
    assert p.errors == []


def test_connector_is_inserted_by_two_clicks_follows_moves_and_routes(open_deck, rig):
    p = open_page(open_deck)
    tab(p, "insert")
    p.click("[data-command='slides.shape']")
    click_item(p, "Connector")
    click(p, A)
    click(p, B)
    p.wait_for_selector(".slot[data-conn]")
    t = save(p, rig)
    assert re.search(r"kind=connector from=a to=b", t)
    assert (
        p.locator(".slot[data-conn] svg line").count() == 1
        and p.locator(".slot[data-conn] svg [marker-end]").count() == 1
    )

    def box():
        return p.evaluate(
            (
                "(() => { const s = document.querySelector('.slot[data-conn]'); return "
                "[s.style.left, s.style.top, s.style.width, s.style.height].join(); })()"
            )
        )

    b0 = box()
    x, y = centre(p, B)
    sx, sy, sw, sh = stage_box(p)
    p.mouse.move(x, y)
    p.mouse.down()
    p.mouse.move(x, y + sh * 0.25, steps=6)
    assert box() != b0  # redrawn live while an end moves
    p.mouse.up()
    p.mouse.click(900, 700)
    right_click(p, ".slot[data-conn]")
    click_item(p, "Route", "Elbow")
    assert "route=elbow" in save(p, rig)
    assert (
        p.locator(".slot[data-conn] svg line").count() == 3
        and p.locator(".slot[data-conn] svg [marker-end]").count() == 1
    )
    p.mouse.click(*centre(p, ".slot[data-conn]"))
    drag_before = box()
    p.mouse.move(*centre(p, ".slot[data-conn]"))
    p.mouse.down()
    p.mouse.move(300, 700, steps=4)
    p.mouse.up()
    assert box() == drag_before  # never moved by hand
    p.mouse.click(900, 700)
    p.keyboard.press("Delete")
    assert p.errors == []


def test_rotated_item_resizes_along_its_own_axes_with_the_opposite_corner_fixed(open_deck, rig):
    p = open_page(open_deck, "# R\n::: block {#r x=30 y=35 w=20 h=14 rotate=30}\nturned\n:::\n")
    click(p, ".slot[data-block=r]")

    def corner(c):
        return centre(p, f".slot[data-block=r] .h[data-c={c}]")

    nw0 = corner("nw")
    se = corner("se")
    p.mouse.move(*se)
    p.mouse.down()
    p.mouse.move(se[0] + 60, se[1] + 40, steps=6)
    p.mouse.up()
    t = save(p, rig)
    assert "rotate=30" in t
    nw1 = corner("nw")
    assert (
        abs(nw1[0] - nw0[0]) < 2 and abs(nw1[1] - nw0[1]) < 2
    )  # the opposite corner did not move on screen
    box = re.search(r"x=([\d.]+) y=([\d.]+) w=([\d.]+) h=([\d.]+)", t)
    assert box, t
    x, y, w, h = [float(v) for v in box.groups()]
    assert w > 20 and h > 14 and (x, y) != (30, 35)  # grown, re-derived
    p.keyboard.press("Escape")
    assert p.errors == []
