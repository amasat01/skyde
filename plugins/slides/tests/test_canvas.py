"""Canvas tools: rulers in points, rays, guides, grid, snap, spacing hints, pane numbers."""

import io
import re

import pytest
from canvashelp import DECK, FIELD, B, select, toggle, zero_at_the_centre
from helpers import (
    THEME,
    VIEW,
    centre,
    click,
    drag,
    prefer,
    ratio,
    ready,
    save,
    stage_box,
    style,
    until,
)
from helpers import near as near_pct
from PIL import Image

A = ".slot[data-block=a]"
C = ".slot[data-block=c]"
D = ".slot[data-block=d]"


def open_page(open_deck, text=DECK, **kw):
    return ready(open_deck(text, **VIEW, **kw))


def ticks(p, ruler):
    """The labelled ticks of a ruler as {pt: pixel along it}."""
    return p.evaluate(
        "r => Object.fromEntries([...document.querySelectorAll(r + ' .tick.major')]"
        ".map((t) => [t.dataset.pt, parseFloat(t.style.left || t.style.top)]))",
        ruler,
    )


def test_rulers_count_points_from_the_slide_centre_at_two_zoom_levels(open_deck):
    p = open_page(open_deck)
    assert p.is_hidden("#ruler-top")
    toggle(p, "rulers")
    p.wait_for_selector("#ruler-top", state="visible")
    for size in ({"width": 1600, "height": 900}, {"width": 1100, "height": 700}):
        p.set_viewport_size(size)
        until(lambda: zero_at_the_centre(p))
        x, y, w, h = stage_box(p)
        px = ticks(p, "#ruler-top")
        far = max(float(v) for v in px)
        assert abs(px[str(int(far))] - px["0"] - far * w / 960) < 1.5  # points, at this zoom
    assert p.errors == []


def test_the_fields_in_points_agree_with_the_rulers_and_move_the_item(open_deck, rig):
    p = open_page(open_deck)
    toggle(p, "rulers")
    select(p, A)
    # block a: x 10 % y 30 % w 10 % h 10 % of 960 x 540 pt, centred axes
    assert [p.input_value(FIELD.format(k)) for k in "xywh"] == ["-384.0", "-108.0", "96.0", "54.0"]
    p.fill(FIELD.format("x"), "-300")
    p.press(FIELD.format("x"), "Enter")
    until(lambda: p.evaluate("getComputedStyle(document.querySelector('.slot.sel')).left") != "")
    p.evaluate("document.activeElement.blur()")
    sx, sy, sw, sh = stage_box(p)
    left = p.evaluate("document.querySelector('.slot.sel').getBoundingClientRect().left")
    assert abs(left - (sx + sw / 2 - 300 * sw / 960)) < 1.5  # where the ruler says -300 is
    assert "x=" in save(p, rig)
    p.fill(FIELD.format("r"), "15")
    p.press(FIELD.format("r"), "Enter")
    p.evaluate("document.activeElement.blur()")
    assert "rotate=15" in save(p, rig)
    assert p.errors == []


def test_rays_show_for_a_selection_only_when_on(open_deck):
    p = open_page(open_deck)
    select(p, A)
    assert p.query_selector_all("#tools .ray") == []
    toggle(p, "rays")
    assert len(p.query_selector_all("#tools .ray")) == 6
    p.mouse.click(5, 5)  # off the stage: nothing selected
    click(p, ".slide")
    until(lambda: p.query_selector_all("#tools .ray") == [])
    assert p.errors == []


def test_a_guide_from_a_ruler_snaps_an_item_survives_a_reload_and_is_deleted_by_dragging_off(
    open_deck, rig
):
    p = open_page(open_deck)
    toggle(p, "rulers")
    sx, sy, sw, sh = stage_box(p)
    gx = sx + sw / 2 + 200 * sw / 960  # the guide at x = 200 pt
    left_ruler = p.evaluate("document.querySelector('#ruler-left').getBoundingClientRect().left")
    p.mouse.move(left_ruler + 10, sy + 100)
    p.mouse.down()
    p.mouse.move(gx, sy + 100, steps=6)
    p.mouse.up()
    until(lambda: len(p.query_selector_all("#tools .uguide:not(.ghost)")) == 1)
    assert abs(float(p.get_attribute("#tools .uguide", "data-at")) - 200) < 3
    assert "guides: [{axis: x" in save(p, rig)
    # an item dragged near the guide snaps its edge to it
    at = float(p.get_attribute("#tools .uguide", "data-at"))
    sel = D
    ix, iy = centre(p, sel)
    p.mouse.move(ix, iy)
    p.mouse.down()
    p.mouse.move(sx + sw / 2 + at * sw / 960 - sw * 0.05 + 4, iy, steps=8)
    p.mouse.up()
    until(lambda: p.evaluate("document.querySelector('.guide') === null"))
    box = p.evaluate(f"document.querySelector('{sel}').getBoundingClientRect().toJSON()")
    assert abs(box["left"] + box["width"] - (sx + sw / 2 + at * sw / 960)) < 2  # its right edge
    # a double-click types its position in points
    gx1, gy1 = centre(p, "#tools .uguide")
    p.mouse.dblclick(gx1, gy1)
    p.fill(".guide-edit", "150")
    p.press(".guide-edit", "Enter")
    until(lambda: p.get_attribute("#tools .uguide", "data-at") == "150")
    assert "at: 150}" in save(p, rig)
    # a reload reads the guide from the front matter
    p.reload()
    ready(p)
    p.evaluate("localStorage.setItem('skyde.plugin.slides.rulers', 'on')")
    p.reload()
    ready(p)
    until(lambda: len(p.query_selector_all("#tools .uguide")) == 1)
    # dragging it back onto the ruler deletes it
    gx0, gy0 = centre(p, "#tools .uguide")
    p.mouse.move(gx0, gy0)
    p.mouse.down()
    p.mouse.move(left_ruler + 8, gy0, steps=6)
    p.mouse.up()
    until(lambda: p.query_selector_all("#tools .uguide") == [])
    assert "guides:" not in save(p, rig) and p.errors == []


def test_the_grid_and_the_snap_switch(open_deck):
    p = open_page(open_deck)
    assert p.get_attribute("[data-command='slides.snap']", "aria-pressed") == "true"
    toggle(p, "grid")
    assert p.evaluate("document.querySelector('#tools').classList.contains('grid')")
    assert p.input_value("#rb-grid-pt") == "20"
    # grid on: a dragged item lands on a multiple of 20 pt from the centre
    sx, sy, sw, sh = stage_box(p)
    drag(p, B, 1.3, 1.1)
    x_pt = (
        float(p.evaluate("document.querySelector('.slot.sel').style.left").rstrip("%")) - 50
    ) * 9.6
    assert abs(x_pt / 20 - round(x_pt / 20)) < 0.05
    # snap off: no guide line is drawn while dragging near another item
    p.click("[data-command='slides.snap']")
    assert p.get_attribute("[data-command='slides.snap']", "aria-pressed") == "false"
    ix, iy = centre(p, C)
    p.mouse.move(ix, iy)
    p.mouse.down()
    p.mouse.move(ix, iy - sh * 0.3, steps=6)
    assert p.query_selector_all(".guide") == []
    p.mouse.up()
    assert p.errors == []


def test_a_drag_snaps_to_an_equal_gap_and_to_a_centre_with_a_spanning_guide(open_deck):
    p = open_page(open_deck)
    sx, sy, sw, sh = stage_box(p)
    # a (x 10..20) and b (x 40..50) leave a gap of 20 %: dragging c in line with them
    # (y 30) to the right of b snaps its left edge to 70 % (a gap of 20 %)
    cx, cy = centre(p, C)
    p.mouse.move(cx, cy)
    p.mouse.down()
    p.mouse.move(cx + sw * 0.006, cy - sh * 0.30, steps=6)  # y 60 -> 30, x 0.6 % too far right
    until(lambda: len(p.query_selector_all(".dist[data-eq]")) >= 1)  # an equal gap, drawn in full
    assert near_pct(style(p, C, "left"), 70)  # the live box already sits on the equal gap
    guide = p.query_selector(".guide[data-axis=y]")
    assert guide is not None  # the top edges line up with a and b
    spans = p.evaluate("g => [parseFloat(g.style.left), parseFloat(g.style.width)]", guide)
    assert spans[0] <= 10.5 and spans[0] + spans[1] >= 79.5  # spans a, b and the dragged box
    p.mouse.up()
    until(lambda: near_pct(style(p, C, "left"), 70))  # snapped to the gap of 20 %
    assert p.errors == []


def test_a_snap_to_the_position_of_an_item_on_another_slide_names_it(open_deck):
    p = open_page(open_deck)
    sx, sy, sw, sh = stage_box(p)
    # slide two has e at x 25..35, y 50..60: dragging d near x 25 % shows its slide
    dx, dy = centre(p, D)
    p.mouse.move(dx, dy)
    p.mouse.down()
    p.mouse.move(dx + sw * 0.15 + 3, dy, steps=8)
    until(lambda: p.query_selector(".guide[data-label]") is not None)
    assert p.get_attribute(".guide[data-label]", "data-label") == "Slide 2"
    p.mouse.up()
    assert p.errors == []


def test_none_of_the_tools_show_while_presenting_or_in_a_thumbnail(open_deck):
    p = open_page(open_deck)
    toggle(p, "rulers")
    toggle(p, "grid")
    toggle(p, "rays")
    select(p, A)
    assert p.query_selector("#thumbs .th #tools, #thumbs .th .ruler, #thumbs .th .uguide") is None
    p.keyboard.press("F5")
    p.wait_for_function("document.querySelector('.deck-root').classList.contains('presenting')")
    for sel in ("#ruler-top", "#ruler-left", "#tools"):
        assert p.evaluate("s => getComputedStyle(document.querySelector(s)).display", sel) == "none"
    sx, sy, sw, sh = stage_box(p)
    assert abs(sw / sh - 16 / 9) < 0.01 and sx >= 0  # the rulers' strip is not reserved
    assert p.errors == []


def test_size_4k_gives_3840_by_2160_pictures_and_keeps_positions(open_deck, rig):
    p = open_page(open_deck)
    p.click("#tab-slides-design")
    p.select_option("#rb-size", "4k")
    text = save(p, rig)
    assert "size: 4k" in text and "x=10 y=30 w=10 h=10" in text  # positions are untouched
    assert p.input_value("#rb-size") == "4k"
    p.select_option("#rb-size", "fhd")
    assert "size:" not in save(p, rig) and p.errors == []


def test_the_drag_readout_is_in_points_like_the_fields(open_deck):
    p = open_page(open_deck)
    sx, sy, sw, sh = stage_box(p)
    x, y = centre(p, B)
    p.mouse.move(x, y)
    p.mouse.down()
    p.mouse.move(x + sw * 0.07, y + sh * 0.05, steps=6)
    text = p.inner_text("#readout")
    numbers = dict(zip("xywh", (float(v) for v in re.findall(r"-?\d+\.\d", text)), strict=True))
    assert text.endswith(" pt")
    for key, value in numbers.items():
        assert abs(float(p.input_value(FIELD.format(key))) - value) <= 0.1
    p.mouse.up()
    assert p.errors == []


def test_rays_run_from_the_item_toward_the_rulers(open_deck):
    p = open_page(open_deck)
    toggle(p, "rulers")
    toggle(p, "rays")
    select(p, B)
    box = p.evaluate(f"document.querySelector('{B}').getBoundingClientRect().toJSON()")
    area = p.evaluate("document.querySelector('#viewport').getBoundingClientRect().toJSON()")
    rays = (
        "axis => [...document.querySelectorAll('#tools .ray[data-axis=' + axis + ']')]"
        ".map((r) => r.getBoundingClientRect().toJSON())"
    )
    up, left = p.evaluate(rays, "x"), p.evaluate(rays, "y")
    assert len(up) == len(left) == 3
    for ray in up:  # ends at the item's top edge, starts past the top ruler
        assert abs(ray["bottom"] - box["top"]) < 1.5 and ray["top"] <= area["top"]
    for ray in left:  # ends at the item's left edge, starts past the left ruler
        assert abs(ray["right"] - box["left"]) < 1.5 and ray["left"] <= area["left"]
    assert p.errors == []


def test_a_drag_snaps_to_a_box_of_the_themes_layout_and_names_it(open_deck):
    deck = "---\nlayout: Title and Content\n---\n::: block {#a x=40 y=40 w=10 h=10}\nA\n:::\n"
    p = ready(open_deck(deck, theme=THEME, **VIEW))
    sx, sy, sw, sh = stage_box(p)
    x, y = centre(p, A)
    p.mouse.move(x, y)
    p.mouse.down()
    p.mouse.move(x - sw * 0.35 + 3, y, steps=8)  # the left edge goes near x = 5 %, the layout's
    until(lambda: p.query_selector(".guide[data-label^='Layout']") is not None)
    assert p.get_attribute(".guide[data-label^='Layout']", "data-label") in (
        "Layout: title",
        "Layout: body",
        "Layout: date",
    )
    p.mouse.up()
    assert p.errors == []


def test_every_ruler_label_is_whole_and_the_fields_line_up(open_deck):
    p = open_page(open_deck)
    toggle(p, "rulers")
    select(p, A)
    for size in ({"width": 1600, "height": 900}, {"width": 1100, "height": 700}):
        p.set_viewport_size(size)
        until(lambda: zero_at_the_centre(p))
        clipped = p.evaluate(
            "[...document.querySelectorAll('#ruler-left .tick.major b')].filter((b) => {"
            " const r = b.getBoundingClientRect();"
            " const ruler = b.closest('.ruler').getBoundingClientRect();"
            " return r.left < ruler.left - 0.5 || r.right > ruler.right + 0.5;}).length"
        )
        assert clipped == 0
    lefts = {
        p.evaluate(f"document.querySelector('{FIELD.format(k)}').getBoundingClientRect().left")
        for k in "xywhr"
    }
    assert max(lefts) - min(lefts) < 0.5
    assert p.errors == []


LOOKS = [(theme, mode) for theme in ("glass", "expressive") for mode in ("light", "dark")]


def blend(colour, over):
    """A CSS colour string (rgb or color(srgb)) with alpha laid over the opaque `over`, as rgb()."""
    numbers = [float(x) for x in re.findall(r"[\d.]+", colour.split("(")[1].split(")")[0])]
    scale = 255 if colour.startswith("color(srgb") else 1
    alpha = numbers[3] if len(numbers) > 3 else 1
    base = [float(x) for x in re.findall(r"[\d.]+", over)[:3]]
    mixed = [alpha * n * scale + (1 - alpha) * b for n, b in zip(numbers[:3], base, strict=True)]
    return "rgb({}, {}, {})".format(*mixed)


@pytest.mark.parametrize(("theme", "mode"), LOOKS)
def test_the_grid_line_is_a_subtle_hairline_against_the_slide(open_deck, theme, mode):
    p = ready(open_deck(DECK, **VIEW, before=prefer(theme, mode)))
    toggle(p, "grid")
    line, slide = p.evaluate(
        "() => { const probe = document.createElement('i');"
        " probe.style.backgroundColor = getComputedStyle(document.querySelector('#tools'))"
        ".getPropertyValue('--grid-line');"
        " document.querySelector('#tools').append(probe);"
        " const line = getComputedStyle(probe).backgroundColor; probe.remove();"
        " return [line, getComputedStyle(document.querySelector('#stage')).backgroundColor]; }"
    )
    assert 1.04 <= ratio(blend(line, slide), slide) <= 1.25
    assert p.evaluate(
        "getComputedStyle(document.querySelector('#tools')).getPropertyValue('--half')"
    )


@pytest.mark.parametrize(("theme", "mode"), LOOKS)
def test_the_ruler_numbers_are_readable_against_what_is_behind_them(open_deck, theme, mode):
    p = ready(open_deck(DECK, **VIEW, before=prefer(theme, mode)))
    toggle(p, "rulers")
    p.evaluate("document.activeElement.blur()")
    until(lambda: zero_at_the_centre(p))
    number = p.evaluate("getComputedStyle(document.querySelector('#ruler-top .tick b')).color")
    box = p.evaluate("document.querySelector('#ruler-top').getBoundingClientRect().toJSON()")
    # the top rows of the strip hold no number or tick: they show what the numbers sit on
    picture = Image.open(
        io.BytesIO(
            p.screenshot(clip={"x": box["x"], "y": box["y"], "width": box["width"], "height": 3})
        )
    ).convert("RGB")
    data = picture.tobytes()  # RGB: three bytes per pixel
    pixels = zip(data[0::3], data[1::3], data[2::3])
    worst = min(ratio(number, "rgb({}, {}, {})".format(*px)) for px in pixels)
    assert worst >= 4.5
