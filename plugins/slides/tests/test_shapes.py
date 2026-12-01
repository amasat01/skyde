"""Shapes in the editor: insert, drag, resize, callout tails and the edits that write their keys."""

import re

from helpers import VIEW, centre, click, css, drag, near, ready, save, stage_box, style, tab

HANDLE_DECK = """# H
```{code-cell} python
:id: h
:show: none
:run: enter
:x: 5
:y: 55
:w: 40
:h: 30
print("h")
```
```{code-cell} python
:id: v
print("v")
```
```{output} h
:x: 55
:y: 55
:w: 40
:h: 30
```
```{code-cell} python
:id: lone
:show: none
:x: 5
:y: 15
:w: 40
:h: 25
1
```
"""


def open_handle_page(open_deck, text=HANDLE_DECK):
    return ready(open_deck(text, **VIEW))


def test_shape_follows_a_box_handle_drag_live_and_callout_tail_on_a_side_edge(open_deck):
    p = open_handle_page(
        open_deck,
        (
            "# S\n::: shape {#a x=10 y=40 w=20 h=20 kind=rect}\n:::\n::: shape {#c x=50 y=40 w=20 "
            "h=20 kind=callout tail=-30,50}\n:::\n::: shape {#r x=50 y=10 w=20 h=20 kind=callout "
            "tail=130,50}\n:::\n"
        ),
    )

    def w():
        return float(p.get_attribute(".slot[data-block=a] svg rect", "width"))

    w0 = w()
    p.mouse.click(*centre(p, ".slot[data-block=a]"))
    x, y = centre(p, ".slot[data-block=a] .h[data-c=se]")
    sx, sy, sw, sh = stage_box(p)
    p.mouse.move(x, y)
    p.mouse.down()
    p.mouse.move(x + sw * 0.1, y, steps=5)
    assert w() > w0 + 100
    p.mouse.up()  # redrawn before the button goes up
    for id, left in (("c", True), ("r", False)):
        pts = [
            tuple(map(float, q.split(",")))
            for q in p.get_attribute(f".slot[data-block={id}] svg polygon", "points").split()
        ]
        box_width = float(p.get_attribute(f".slot[data-block={id}] svg", "viewBox").split()[2])
        assert (
            (pts[2][0] < 0) if left else (pts[2][0] > box_width)
        )  # the tip lies beyond the side edge
        assert (
            pts[1][0] == pts[3][0] == (0 if left else box_width) and pts[1][1] != pts[3][1]
        )  # and the base sits on that edge
    assert p.errors == []


SHAPES_DECK = """# S
::: block {#t1 x=10 y=20 w=20 h=10}
one
:::
::: block {#t2 x=40 y=20 w=20 h=10}
two
:::
::: shape {#s1 x=10 y=50 w=20 h=20 kind=ellipse}
hi
:::
::: block {#g x=65 y=20 w=30 h=10}
<span style="color:linear-gradient(90deg, #f00, #00f)">grad</span>
:::
```{code-cell} python
:id: top
:x: 60
:y: 0
:w: 30
:h: 20
print(1)
```
```{code-cell} python
:id: c
:x: 5
:y: 75
:w: 30
:h: 20
print(2)
```
```{output} c
:x: 45
:y: 75
:w: 30
:h: 20
```
"""


SH = ".slot[data-block=s1]"


def open_shapes_page(open_deck, text=SHAPES_DECK):
    return ready(open_deck(text, **VIEW))


def add(p, label):
    tab(p, "insert")
    p.click("[data-command='slides.shape']")
    p.click(f"#menu button:text-is('{label}')")
    p.wait_for_selector(".slot.sel .pt, .slot.sel svg")


def test_shape_menu_inserts_every_kind_and_renders_one_svg(open_deck, rig):
    p = open_shapes_page(open_deck)
    tab(p, "insert")
    p.click("[data-command='slides.shape']")
    assert p.locator("#menu button").count() == 9  # + Connector
    p.keyboard.press("Escape")
    for label, kind, tag in [
        ("Rectangle", "rect", "rect"),
        ("Rounded rectangle", "rounded", "rect[rx]"),
        ("Ellipse", "ellipse", "ellipse"),
        ("Line", "line", "line"),
        ("Arrow", "arrow", "line[marker-end]"),
        ("Callout", "callout", "polygon"),
    ]:
        add(p, label)
        t = save(p, rig)
        assert re.search(rf"::: shape {{#shape-\w+ x=35 y=\d+ w=\d+ h=\d+ kind={kind}}}", t), (
            kind,
            t[-200:],
        )
        assert p.locator(f".slot.sel svg {tag}").count() == 1, kind
    add(p, "Highlight")
    t = save(p, rig)
    assert "kind=rect fill=var(--accent1) opacity=25 stroke=var(--accent1) width=3}" in t
    assert css(p, ".slot.sel svg rect", "fillOpacity") == "0.25" and p.errors == []


def test_shape_bar_fill_outline_width_dash_opacity_and_one_undo_each(open_deck, rig):
    p = open_shapes_page(open_deck)
    click(p, SH)
    p.wait_for_selector("#fmt-shape", state="visible")
    assert css(p, SH + " ellipse", "fill") != "none" and p.is_visible(
        "#fmt-text"
    )  # the text controls apply to its text too
    p.click("#fmt-fill")
    assert p.inner_text("#fmt-auto") == "No fill" and p.is_hidden("#fmt-tabs")
    p.click("#fmt-panel .sw[title='Red']")
    assert "fill=#ff0000" in save(p, rig) and css(p, SH + " ellipse", "fill") == "rgb(255, 0, 0)"
    p.click("#fmt-line")
    assert p.inner_text("#fmt-auto") == "No outline"
    p.click("#fmt-panel .sw[title='Blue']")
    p.select_option("#fmt-w", "6")
    t = save(p, rig)
    assert (
        "stroke=#0070c0" in t and "width=6" in t and css(p, SH + " ellipse", "strokeWidth") == "6px"
    )
    p.click("[data-f=dash]")
    p.fill("#fmt-op", "40")
    p.press("#fmt-op", "Enter")
    t = save(p, rig)
    assert " dash" in t and "opacity=40" in t
    p.click("#fmt-fill")
    p.click("#fmt-auto")
    assert "fill=none" in save(p, rig)
    p.evaluate("document.activeElement.blur()")
    for _ in range(6):
        p.keyboard.press("ControlOrMeta+z")
    assert save(p, rig) == SHAPES_DECK and p.errors == []


def test_line_ends_and_callout_tail_are_dragged(open_deck, rig):
    p = open_shapes_page(open_deck)
    add(p, "Arrow")
    sx, sy, sw, sh = stage_box(p)
    assert p.locator(".slot.sel .pt:not([data-p=rot])").count() == 2 and p.is_hidden(
        ".slot.sel > .h[data-c=se]"
    )
    x, y = centre(p, ".slot.sel .pt[data-p=a]")
    p.mouse.move(x, y)
    p.mouse.down()
    p.mouse.move(x + sw * 0.4, y + sh * 0.05, steps=5)
    p.mouse.up()  # start dragged past the end
    t = save(p, rig)
    arrow = re.search(r"\{[^}]*kind=arrow[^}]*\}", t)  # the arrow's own attributes
    assert arrow and "flip=h" in arrow.group(0), t[-200:]
    add(p, "Callout")
    assert p.locator(".slot.sel .pt[data-p=tail]").count() == 1
    x, y = centre(p, ".slot.sel .pt[data-p=tail]")
    p.mouse.move(x, y)
    p.mouse.down()
    p.mouse.move(x + sw * 0.05, y, steps=4)
    p.mouse.up()
    mm = re.search(r"kind=callout tail=(\d+)(?:\.\d)?,(\d+)", save(p, rig))
    assert mm and 43 <= int(mm.group(1)) <= 47 and mm.group(2) == "130", save(p, rig)[-200:]
    assert p.errors == []


def test_gradient_tab_writes_the_colour_for_the_box_and_the_inline_span_is_drawn(open_deck, rig):
    p = open_shapes_page(open_deck)
    click(p, ".slot[data-block=t1]")
    p.click("#fmt-color")
    assert p.is_visible("#fmt-tabs")
    p.click("#fmt-tabs [data-t=grad]")
    assert p.is_visible("#fmt-grad")
    p.click("#fmt-panel .sw[title='Red']")
    p.click("#fmt-panel .sw[title='Blue']")
    p.select_option("#gr-ang", "135")
    assert "135deg" in p.get_attribute("#gr-prev", "style") and "rgb(255, 0, 0)" in p.get_attribute(
        "#gr-prev", "style"
    )
    p.click("#gr-ok")
    assert 'color="linear-gradient(135deg, #ff0000, #0070c0)"' in save(p, rig)
    b = ".slot[data-block=t1] .block"
    assert css(p, b, "backgroundClip") == "text" and css(p, b, "color") == "rgba(0, 0, 0, 0)"
    s = ".slot[data-block=g] span"
    assert css(p, s, "backgroundClip") == "text" and "linear-gradient" in css(
        p, s, "backgroundImage"
    )
    p.keyboard.press("ControlOrMeta+z")
    assert "linear-gradient" not in css(p, b, "backgroundImage") and p.errors == []


def test_text_controls_apply_to_every_text_box_of_a_selection_in_one_undo_step(open_deck, rig):
    p = open_shapes_page(open_deck)
    click(p, ".slot[data-block=t1]")
    click(p, ".slot[data-block=t2]", "Shift")
    p.wait_for_selector("#fmt-text", state="visible")
    p.click("[data-f=bold]")
    p.click("[data-a=align][data-v=center]")
    p.click("#fmt-color")
    p.click("#fmt-panel .sw[title='Red']")
    t = save(p, rig)
    assert t.count(" bold") == 2 and t.count("align=center") == 2 and t.count("color=#ff0000") == 2
    assert p.locator(".slot.sel").count() == 2
    p.keyboard.press("ControlOrMeta+z")
    t = save(p, rig)
    assert "color=#ff0000" not in t and t.count(" bold") == 2  # the colour is one step for both
    p.keyboard.press("ControlOrMeta+z")
    p.keyboard.press("ControlOrMeta+z")
    assert save(p, rig) == SHAPES_DECK


def test_cell_grip_stays_reachable_at_the_top_edge(open_deck):
    p = open_shapes_page(open_deck)
    slot_sel = ".slot[data-for=top]"
    p.hover(slot_sel)
    g = p.locator(slot_sel + " .grip").bounding_box()
    sb = stage_box(p)
    assert g["y"] >= sb[1] - 0.5 and "low" in p.get_attribute(slot_sel, "class")
    assert p.evaluate(
        "([x, y]) => document.elementFromPoint(x, y).classList.contains('grip')",
        [g["x"] + g["width"] / 2, g["y"] + g["height"] / 2],
    )
    drag(p, slot_sel + " .grip", -5, 10)
    assert (
        near(style(p, slot_sel, "left"), 55)
        and near(style(p, slot_sel, "top"), 10)
        and "sel" in p.get_attribute(slot_sel, "class")
    )
    p.hover(".slot[data-for=c]")
    assert "low" not in p.get_attribute(".slot[data-for=c]", "class")


def test_output_duplicate_and_paste_get_their_own_id_and_cell(open_deck, rig):
    p = open_shapes_page(open_deck)
    output_slot = ".slot[data-output=c]"
    click(p, output_slot)
    p.keyboard.press("ControlOrMeta+d")
    t = save(p, rig)
    outs = re.findall(r"```\{output\} (\S+)\n(?::id: (\S+)\n)?", t)
    assert (
        len(outs) == 2
        and outs[1][0] == "c"
        and outs[1][1].startswith("out-")
        and p.locator(".slot.sel").count() == 1
    )  # alone: still the original cell
    p.keyboard.press("Escape")
    p.hover(".slot[data-for=c]")
    x, y = centre(p, ".slot[data-for=c] .grip")
    p.mouse.click(x, y)
    click(p, output_slot, "Shift")
    assert p.locator(".slot.sel").count() == 2
    p.keyboard.press("ControlOrMeta+d")
    t = save(p, rig)
    cells = re.findall(r"\{code-cell\} python\n:id: (\S+)", t)
    assert len(cells) == 3
    new = [c for c in cells if c not in ("top", "c")][0]
    assert re.search(rf"```\{{output\}} {new}\n", t), t[
        -400:
    ]  # together: the pasted output points at the pasted cell


def test_arrow_keys_home_end_esc_in_the_arrange_appear_and_panel_menus(open_deck, rig):
    p = open_shapes_page(open_deck)
    click(p, ".slot[data-block=t1]")

    def foc():
        return p.evaluate("document.activeElement.textContent")

    p.click("#fmt [data-m=arr]")
    p.keyboard.press("ArrowDown")
    assert foc() == "Bring to front"
    p.keyboard.press("ArrowDown")
    assert foc() == "Bring forward"
    p.keyboard.press("ArrowUp")
    p.keyboard.press("ArrowUp")
    assert foc() == "Align bottom"  # wraps; disabled entries are skipped
    p.keyboard.press("Home")
    assert foc() == "Bring to front"
    p.keyboard.press("End")
    assert foc() == "Align bottom"
    p.keyboard.press("Home")
    p.keyboard.press("Enter")
    assert (
        p.is_hidden("#menu")
        and re.search(r"#t1 [^}]*z=\d", save(p, rig))
        and p.locator(".slot[data-block=t1].sel").count() == 1
    )
    p.click("#fmt [data-m=app]")
    p.keyboard.press("ArrowDown")
    assert foc() == "With the slide"
    p.keyboard.press("Escape")
    assert p.is_hidden("#menu")
    p.click("#thumbs .th:nth-child(1)", button="right")
    p.keyboard.press("End")
    assert foc().startswith("Layout")
    p.keyboard.press("Escape")
    assert p.is_hidden("#menu") and p.errors == []


def test_line_is_diagonal_and_flip_mirrors_it(open_deck):
    p = open_shapes_page(
        open_deck,
        (
            "# L\n::: shape {#a x=10 y=40 w=20 h=20 kind=line}\n:::\n::: shape {#b x=50 y=40 w=20 "
            "h=20 kind=arrow flip=v}\n:::\n"
        ),
    )

    def at(s, k):
        return p.get_attribute(f".slot[data-block={s}] line", k)

    assert (
        (at("a", "y1"), at("a", "y2")) == ("0%", "100%")
        and (at("b", "y1"), at("b", "y2")) == ("100%", "0%")
        and (at("b", "x1"), at("b", "x2")) == ("0%", "100%")
    )
