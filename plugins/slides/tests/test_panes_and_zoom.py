"""The format pane's grip, the fit of the whole slide, and the Edit-mode zoom and pan."""

import pytest
from canvashelp import DECK, FIELD, B, select, toggle, zero_at_the_centre
from helpers import VIEW, centre, ready, save, stage_box, until

GRIP = "#fmt-grip"
PANE = "document.querySelector('#fmt').getBoundingClientRect().width"
ZOOM_IN = "ControlOrMeta+="
ZOOM_OUT = "ControlOrMeta+-"
FIT = "ControlOrMeta+0"


def open_page(open_deck, **kw):
    p = ready(open_deck(DECK, **{**VIEW, **kw}))
    p.wait_for_selector(GRIP, state="visible")
    p.keyboard.press(FIT)  # the zoom of a deck is remembered by the browser: start at fit
    return p


def pane_width(p):
    return p.evaluate(PANE)


def scale(p):
    """The stage's scale: its on-screen width over its design width."""
    return stage_box(p)[2] / 1920


def key_grip(p, key):
    p.focus(GRIP)
    p.keyboard.press(key)


def inside_viewport(p):
    """True when the stage's four corners and its edge line sit inside the space of the rulers."""
    x, y, w, h = stage_box(p)
    return p.evaluate(
        "([x, y, w, h]) => { const v = document.querySelector('#viewport').getBoundingClientRect();"
        " const ruler = document.querySelector('#ruler-left').offsetWidth;"
        " return x >= v.left + ruler + 1 && y >= v.top + ruler + 1"
        " && x + w <= v.right - 1 && y + h <= v.bottom - 1; }",
        [x, y, w, h],
    )


def test_the_grip_resizes_by_drag_and_keys_keeps_its_width_and_resets(open_deck):
    p = open_page(open_deck)
    first = pane_width(p)
    key_grip(p, "ArrowLeft")
    until(lambda: abs(pane_width(p) - (first + 16)) < 1)
    key_grip(p, "End")
    until(lambda: abs(pane_width(p) - 200) < 1)
    key_grip(p, "Home")
    until(lambda: abs(pane_width(p) - 520) < 1)
    x, y = centre(p, GRIP)
    p.mouse.move(x, y)
    p.mouse.down()
    p.mouse.move(x + 120, y, steps=5)  # to the right: narrower
    p.mouse.up()
    until(lambda: abs(pane_width(p) - 400) < 2)
    p.reload()
    ready(p)
    p.wait_for_selector(GRIP, state="visible")
    assert abs(pane_width(p) - 400) < 2  # remembered by this browser
    x, y = centre(p, GRIP)
    p.mouse.dblclick(x, y)
    until(lambda: abs(pane_width(p) - first) < 1)  # back to the default
    assert p.errors == []


def key_left_grip(p, key):
    p.focus("#pgrip")
    p.keyboard.press(key)


def collapse_left_panel(p):
    p.click("#tab-view")
    p.click("#ptoggle")
    p.wait_for_selector("#panel", state="hidden")


@pytest.mark.parametrize("size", [(1280, 800), (1600, 900)])
@pytest.mark.parametrize("right", ["End", "Home"])  # the narrowest and the widest format pane
@pytest.mark.parametrize("left", ["End", "Home", "collapsed"])  # and the slide panel likewise
def test_the_whole_slide_fits_between_the_panes_at_every_pane_width(open_deck, size, right, left):
    p = open_page(open_deck, viewport={"width": size[0], "height": size[1]})
    toggle(p, "rulers")
    if left == "collapsed":
        collapse_left_panel(p)
    else:
        key_left_grip(p, left)
    key_grip(p, right)
    until(lambda: abs(pane_width(p) - (200 if right == "End" else 520)) < 1)
    until(lambda: inside_viewport(p))
    p.keyboard.press(ZOOM_IN)
    p.keyboard.press(FIT)
    until(lambda: inside_viewport(p))
    assert p.errors == []


GRIPS = {  # grip, pane, the arrow that widens it, the narrowest and widest width
    "left": ("#pgrip", "#panel", "ArrowRight", 160, 520),
    "right": ("#fmt-grip", "#fmt", "ArrowLeft", 200, 520),
}


@pytest.mark.parametrize("which", GRIPS)
def test_both_grips_share_one_pattern_of_keys_clamp_memory_and_reset(open_deck, which):
    grip, pane, widen, narrowest, widest = GRIPS[which]
    p = open_page(open_deck)

    def width():
        return p.evaluate(f"document.querySelector('{pane}').getBoundingClientRect().width")

    default = width()
    p.focus(grip)
    p.keyboard.press(widen)
    until(lambda: abs(width() - (default + 16)) < 1)
    p.keyboard.press(f"Shift+{widen}")
    until(lambda: abs(width() - (default + 16 + 64)) < 1)
    p.keyboard.press("End")
    until(lambda: abs(width() - narrowest) < 1)
    p.keyboard.press("Home")
    until(lambda: abs(width() - widest) < 1)
    p.keyboard.press(widen)
    assert abs(width() - widest) < 1  # clamped
    p.keyboard.press("End")
    until(lambda: abs(width() - narrowest) < 1)
    p.reload()
    ready(p)
    p.wait_for_selector(grip, state="visible")
    until(lambda: abs(width() - narrowest) < 1)  # remembered by this browser
    x, y = centre(p, grip)
    p.mouse.dblclick(x, y)
    until(lambda: abs(width() - default) < 1)  # the default again
    assert p.errors == []


def test_zoom_keys_step_and_fit_without_the_browser_zooming(open_deck):
    p = open_page(open_deck)
    fit = scale(p)
    prevented = (
        "key => { const e = new KeyboardEvent('keydown', {key, ctrlKey: true, bubbles: true,"
        " cancelable: true}); document.body.dispatchEvent(e); return e.defaultPrevented; }"
    )
    assert all(p.evaluate(prevented, k) for k in "=-0")
    until(lambda: abs(scale(p) - fit) < 0.005)  # those keys left it at fit or stepped back to it
    p.keyboard.press(ZOOM_IN)
    until(lambda: abs(scale(p) - 0.75) < 0.005)
    p.keyboard.press(ZOOM_OUT)
    until(lambda: abs(scale(p) - 0.5) < 0.005)
    p.keyboard.press(FIT)
    until(lambda: abs(scale(p) - fit) < 0.005)
    p.click("#tab-view")
    p.click("#rb-zoom-in")
    until(lambda: abs(scale(p) - 0.75) < 0.005)
    assert p.inner_text("#rb-zoom-val") == "75%" and p.errors == []


def test_wheel_zoom_keeps_the_point_under_the_pointer(open_deck):
    p = open_page(open_deck)
    x, y, w, h = stage_box(p)
    pointer = (x + w * 0.3, y + h * 0.4)

    def under(p):
        x, y, w, h = stage_box(p)
        return ((pointer[0] - x) / w, (pointer[1] - y) / h)

    before = under(p)
    wheel(p, pointer, deltaY=-150, ctrlKey=True)  # a trackpad pinch: ctrlKey, small deltas
    until(lambda: scale(p) > 0.65)
    after = under(p)
    assert abs(after[0] - before[0]) < 0.003 and abs(after[1] - before[1]) < 0.003
    assert p.errors == []


WHEEL = """([x, y, init, legacy]) => {
  const e = new WheelEvent('wheel',
    {clientX: x, clientY: y, bubbles: true, cancelable: true, ...init});
  if (legacy !== null) Object.defineProperty(e, 'wheelDeltaY', {value: legacy});
  document.querySelector('#viewport').dispatchEvent(e);
  return e.defaultPrevented;
}"""
TRACKPAD = -3  # a legacy wheelDeltaY that is not a whole number of notches: the shape of a trackpad
NOTCH_UP = 120  # one notch of a mouse wheel, scrolled up (a whole number of notches)
NOTCH_DOWN = -120


def wheel(p, at, legacy: int | None = TRACKPAD, **init):
    """Dispatch a wheel event over the viewport at the client point `at`; True if it was handled."""
    return p.evaluate(WHEEL, [at[0], at[1], init, legacy])


def zoom_to_200(p):
    for _ in range(4):  # from fit: 75, 100, 150, 200 %
        p.keyboard.press(ZOOM_IN)
    until(lambda: abs(scale(p) - 2) < 0.005)


def test_a_zoomed_slide_pans_by_wheel_scrollbar_and_space_drag(open_deck):
    p = open_page(open_deck)
    toggle(p, "rulers")
    zoom_to_200(p)
    assert p.is_visible("#zoom-h") and p.is_visible("#zoom-v")
    x0, y0, _, _ = stage_box(p)
    wheel(p, (700, 400), deltaY=120)  # a trackpad scroll down
    until(lambda: abs(stage_box(p)[1] - (y0 - 120)) < 1.5)
    x1, y1, _, _ = stage_box(p)
    p.evaluate("document.activeElement.blur()")  # Space on a focused button presses the button
    p.keyboard.down(" ")
    p.mouse.move(700, 400)
    p.mouse.down()
    p.mouse.move(640, 400, steps=4)
    p.mouse.up()
    p.keyboard.up(" ")
    until(lambda: abs(stage_box(p)[0] - (x1 - 60)) < 1.5)
    p.evaluate("document.querySelector('#zoom-h').scrollLeft += 40")
    until(lambda: abs(stage_box(p)[0] - (x1 - 100)) < 1.5)
    until(lambda: zero_at_the_centre(p))  # the rulers follow the pan
    assert p.errors == []


def test_a_drag_at_200_percent_moves_the_item_by_the_expected_points(open_deck, rig):
    p = open_page(open_deck)
    toggle(p, "rulers")
    p.click("[data-command='slides.snap']")  # nothing to snap to: the move is the drag
    zoom_to_200(p)
    select(p, B)
    x_before = float(p.input_value(FIELD.format("x")))
    x, y = centre(p, B)
    p.mouse.move(x, y)
    p.mouse.down()
    p.mouse.move(x + 100, y, steps=6)  # 100 px at 200 % is 50 stage px, 25 pt
    p.mouse.up()
    until(lambda: abs(float(p.input_value(FIELD.format("x"))) - (x_before + 25)) < 1.2)
    assert "x=" in save(p, rig) and p.errors == []


def test_presenting_starts_at_fit_and_the_zoom_is_remembered_for_the_deck(open_deck):
    p = open_page(open_deck)
    zoom_to_200(p)
    p.keyboard.press("F5")
    p.wait_for_function("document.querySelector('.deck-root').classList.contains('presenting')")
    x, y, w, h = stage_box(p)
    assert x >= 0 and y >= 0 and x + w <= 1600 and y + h <= 900 and abs(w / h - 16 / 9) < 0.01
    p.keyboard.press("Escape")
    p.wait_for_function("!document.querySelector('.deck-root').classList.contains('presenting')")
    until(lambda: abs(scale(p) - 2) < 0.005)  # back in Edit mode at the zoom it had
    p.reload()
    ready(p)
    until(lambda: abs(scale(p) - 2) < 0.005)
    assert p.errors == []


TICKS = """() => {
  const s = document.querySelector('#stage').getBoundingClientRect(), k = s.width / 960;
  const centre = {top: s.left + s.width / 2, left: s.top + s.height / 2};
  const off = [];
  let count = 0;
  for (const side of ['top', 'left'])
    for (const t of document.querySelectorAll('#ruler-' + side + ' .tick')) {
      const r = t.getBoundingClientRect(), at = side === 'top' ? r.left : r.top;
      count++;
      if (Math.abs(at - (centre[side] + t.dataset.pt * k)) > 1) off.push([side, t.dataset.pt]);
    }
  return {count, off};
}"""


def rulers_match_the_slide(p):
    """True when every ruler tick sits where the stage puts that point, within 1 px."""
    got = p.evaluate(TICKS)
    return got["count"] > 20 and got["off"] == []


@pytest.mark.parametrize("key", ["Home", "End"])
def test_the_rulers_match_the_slide_after_the_pane_is_resized(open_deck, key):
    p = open_page(open_deck)
    toggle(p, "rulers")
    key_grip(p, key)
    until(lambda: abs(pane_width(p) - (520 if key == "Home" else 200)) < 1)
    until(lambda: rulers_match_the_slide(p))
    until(lambda: zero_at_the_centre(p))
    assert p.errors == []


def test_the_rulers_match_the_slide_at_200_percent_after_a_pan(open_deck):
    p = open_page(open_deck)
    toggle(p, "rulers")
    p.evaluate("document.activeElement.blur()")
    zoom_to_200(p)
    wheel(p, (700, 400), deltaX=-300, deltaY=150)  # a trackpad scroll
    until(lambda: rulers_match_the_slide(p))
    assert p.errors == []


def test_the_zoomed_slide_is_clipped_inside_the_rulers_which_have_no_fill(open_deck):
    p = open_page(open_deck)
    toggle(p, "rulers")
    p.evaluate("document.activeElement.blur()")
    zoom_to_200(p)
    wheel(p, (700, 400), deltaX=-1300, deltaY=-900)  # the slide's top-left lies under the strips
    until(
        lambda: (
            p.evaluate("document.querySelector('.slot[data-block=a]').getBoundingClientRect().top")
            > 160
        )
    )
    clear = p.evaluate(
        "() => ['#ruler-top', '#ruler-left', '#ruler-top .tick b'].map((s) =>"
        " getComputedStyle(document.querySelector(s)).backgroundColor)"
    )
    assert clear == ["rgba(0, 0, 0, 0)"] * 3  # only ticks and numbers
    clip = p.evaluate(
        "() => { const rect = (s) => document.querySelector(s).getBoundingClientRect();"
        " const c = rect('#canvas'), t = rect('#ruler-top'), l = rect('#ruler-left');"
        " const under = (r, dx, dy) => document.elementFromPoint(r.left + dx, r.top + dy);"
        " return {edges: [c.top - t.bottom, c.left - l.right],"
        "  clips: getComputedStyle(document.querySelector('#canvas')).overflow,"
        "  top: under(t, 300, 3).closest('.ruler')?.id,"
        "  left: under(l, 3, 300).closest('.ruler')?.id,"
        "  stage: !!document.querySelector('#stage').contains(under(t, 300, 3))}; }"
    )
    assert clip["edges"] == [0, 0] and clip["clips"] == "hidden"  # the box ends at the strips
    assert clip["top"] == "ruler-top" and clip["left"] == "ruler-left" and not clip["stage"]
    assert p.errors == []


def test_a_mouse_notch_zooms_one_step_around_the_pointer(open_deck):
    p = open_page(open_deck)
    x, y, w, h = stage_box(p)
    pointer = (x + w * 0.3, y + h * 0.4)
    fit = scale(p)

    def at():
        x, y, w, h = stage_box(p)
        return ((pointer[0] - x) / w, (pointer[1] - y) / h)

    before = at()
    # a mouse notch: pixel mode, a vertical delta of one notch, wheelDeltaY a whole notch
    assert wheel(p, pointer, NOTCH_UP, deltaY=-100)
    until(lambda: abs(scale(p) - 0.75) < 0.005)  # the next step above fit
    assert abs(at()[0] - before[0]) < 0.003 and abs(at()[1] - before[1]) < 0.003
    # Firefox reports a notch in lines (deltaMode 1), which is a mouse whatever the pixel delta
    assert wheel(p, pointer, None, deltaMode=1, deltaY=3)
    until(lambda: abs(scale(p) - 0.5) < 0.005)  # and a step down again
    assert fit < 0.5 + 0.2 and p.errors == []


def test_a_trackpad_scroll_pans_by_its_delta_and_does_not_zoom(open_deck):
    p = open_page(open_deck)
    zoom_to_200(p)
    x0, y0, _, _ = stage_box(p)
    # a trackpad: small pixel deltas with a horizontal part, wheelDeltaY not a whole notch
    assert wheel(p, (700, 400), deltaX=30, deltaY=45)
    until(lambda: abs(stage_box(p)[0] - (x0 - 30)) < 1.5 and abs(stage_box(p)[1] - (y0 - 45)) < 1.5)
    assert abs(scale(p) - 2) < 0.005
    # a trackpad scroll while the slide fits has nothing to pan: it is left alone
    p.keyboard.press(FIT)
    until(lambda: scale(p) < 1)
    assert not wheel(p, (700, 400), deltaX=0, deltaY=45) and p.errors == []


def test_a_ctrl_wheel_zooms_with_any_device_shape(open_deck):
    p = open_page(open_deck)
    fit = scale(p)
    assert wheel(p, (700, 400), deltaY=-100, ctrlKey=True)  # a pinch (or Cmd + trackpad scroll)
    until(lambda: scale(p) > fit * 1.5)
    # Ctrl + a mouse notch is one step, not the continuous zoom of a pinch
    p.keyboard.press(FIT)
    until(lambda: abs(scale(p) - fit) < 0.005)
    assert wheel(p, (700, 400), NOTCH_UP, deltaY=-100, ctrlKey=True)
    until(lambda: abs(scale(p) - 0.75) < 0.005)
    assert p.errors == []


def test_shift_with_a_mouse_notch_pans_across_instead_of_zooming(open_deck):
    p = open_page(open_deck)
    zoom_to_200(p)
    x0, y0, _, _ = stage_box(p)
    # a notch with Shift held, the vertical delta left as it is (the browser did not swap axes)
    assert wheel(p, (700, 400), NOTCH_DOWN, deltaY=100, shiftKey=True)
    until(lambda: abs(stage_box(p)[0] - (x0 - 100)) < 1.5)
    assert abs(stage_box(p)[1] - y0) < 1.5 and abs(scale(p) - 2) < 0.005 and p.errors == []


def test_a_safari_pinch_gesture_zooms_by_its_scale_and_is_default_prevented(open_deck):
    p = open_page(open_deck)
    fit = scale(p)
    result = p.evaluate(
        "() => { const v = document.querySelector('#viewport'), r = v.getBoundingClientRect();"
        " const send = (type, scale) => {"
        "  const e = new Event(type, {cancelable: true, bubbles: true});"
        "  Object.assign(e, {scale, clientX: r.left + 400, clientY: r.top + 300});"
        "  v.dispatchEvent(e); return e.defaultPrevented; };"
        " return [send('gesturestart', 1), send('gesturechange', 1.5), send('gestureend', 1.5)]; }"
    )
    assert result == [True, True, True]
    until(lambda: abs(scale(p) - fit * 1.5) < 0.01)
    assert p.errors == []


def test_wheel_outside_the_slide_area_or_while_presenting_does_not_zoom(open_deck):
    p = open_page(open_deck)
    fit = scale(p)
    for selector in ("#panel", "#notes-pane", "#fmt"):
        box = p.evaluate(f"document.querySelector('{selector}').getBoundingClientRect().toJSON()")
        p.evaluate(
            "([x, y, s]) => document.querySelector(s).dispatchEvent(new WheelEvent('wheel',"
            " {deltaY: -100, ctrlKey: true, clientX: x, clientY: y, bubbles: true}))",
            [box["x"] + box["width"] / 2, box["y"] + box["height"] / 2, selector],
        )
    assert abs(scale(p) - fit) < 0.005  # nothing zoomed
    p.keyboard.press("F5")
    p.wait_for_function("document.querySelector('.deck-root').classList.contains('presenting')")
    presenting = stage_box(p)
    wheel(p, (700, 400), NOTCH_UP, deltaY=-100)
    wheel(p, (700, 400), deltaY=-100, ctrlKey=True)
    assert stage_box(p) == presenting and p.errors == []


def test_a_trackpad_step_that_lands_on_a_whole_notch_still_pans(open_deck):
    p = open_page(open_deck)
    zoom_to_200(p)
    x0, y0, _, _ = stage_box(p)
    # a trackpad pixel delta of -40 keeps the legacy relation wheelDeltaY = -3 * deltaY = 120, a
    # whole notch by value: the relation says trackpad, so it pans (down by -40, i.e. back up)
    assert wheel(p, (700, 400), 120, deltaY=-40)
    until(lambda: abs(stage_box(p)[1] - (y0 + 40)) < 1.5)
    # the same for a delta of 80 (wheelDeltaY -240)
    assert wheel(p, (700, 400), -240, deltaY=80)
    until(lambda: abs(stage_box(p)[1] - (y0 + 40 - 80)) < 1.5)
    assert abs(scale(p) - 2) < 0.005 and abs(stage_box(p)[0] - x0) < 1.5 and p.errors == []


def test_mouse_notches_of_chromium_and_webkit_zoom_one_step_each(open_deck):
    p = open_page(open_deck)
    # Chromium mouse: a 100 px delta with wheelDeltaY -120 (no -3x relation)
    assert wheel(p, (700, 400), -120, deltaY=100)
    until(lambda: abs(scale(p) - 0.5) < 0.005)  # the step below fit
    # WebKit-style mouse: a 4 px delta with wheelDeltaY -120 (no -3x relation either)
    assert wheel(p, (700, 400), -120, deltaY=4)
    until(lambda: abs(scale(p) - 0.25) < 0.005)  # and the one below that
    assert p.errors == []
