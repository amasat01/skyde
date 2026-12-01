"""Ink while presenting."""

from helpers import open_presenter, settle

DECK = "# One\n\nsome text\n\n---\n\n# Two\n"


PRES = "document.querySelector('.deck-root').classList.contains('presenting')"


N = "document.querySelectorAll('#ink path').length"


def start(open_deck, **kw):
    p = open_deck(DECK, viewport={"width": 1600, "height": 900}, **kw)
    p.keyboard.press("F5")
    p.wait_for_function(PRES)
    return p


def stroke(p, x0=300, y0=300, x1=700, y1=500):
    p.mouse.move(x0, y0)
    p.mouse.down()
    p.mouse.move((x0 + x1) // 2, y1, steps=4)
    p.mouse.move(x1, y0, steps=4)
    p.mouse.up()


def test_pen_highlighter_eraser_clear_and_per_slide(open_deck):
    p = start(open_deck)
    p.keyboard.press("p")
    stroke(p)
    p.wait_for_function(f"{N} === 1")
    assert p.get_attribute("#ink path", "stroke") == "#ff3b3b"
    p.keyboard.press("h")
    stroke(p, 300, 600, 700, 700)
    p.wait_for_function(f"{N} === 2")
    assert (
        p.evaluate("document.querySelectorAll('#ink path')[1].getAttribute('stroke-opacity')")
        == "0.35"
    )
    p.keyboard.press("e")
    p.mouse.move(300, 300)
    p.mouse.down()
    p.mouse.up()
    p.wait_for_function(f"{N} === 1")  # the pen stroke starts at (300,300)
    p.keyboard.press("Escape")
    assert p.evaluate(PRES) and not p.evaluate(
        "document.body.hasAttribute('data-tool')"
    )  # Esc puts the tool down first
    p.keyboard.press("ArrowRight")
    p.wait_for_function(f"{N} === 0")  # per-slide ink
    p.keyboard.press("ArrowLeft")
    p.wait_for_function(f"{N} === 1")  # kept for the show
    p.keyboard.press("c")
    p.wait_for_function(f"{N} === 0")
    p.keyboard.press("p")
    stroke(p)
    p.keyboard.press("f")
    p.wait_for_function(f"!{PRES}")
    assert p.evaluate(N) == 0  # End show clears


def test_stroke_survives_resize_in_stage_coordinates(open_deck):
    p = start(open_deck)
    p.keyboard.press("p")
    stroke(p)
    p.wait_for_function(f"{N} === 1")
    d = p.get_attribute("#ink path", "d")
    w0 = p.evaluate("document.querySelector('#ink path').getBoundingClientRect().width")
    p.set_viewport_size({"width": 800, "height": 450})
    settle(p)
    assert p.get_attribute("#ink path", "d") == d
    w1 = p.evaluate("document.querySelector('#ink path').getBoundingClientRect().width")
    assert 0.4 < w1 / w0 < 0.6


def test_ink_is_mirrored_in_the_presenter_window(open_deck):
    p = open_deck(DECK, viewport={"width": 1600, "height": 900})
    pp = open_presenter(p)
    p.bring_to_front()
    p.keyboard.press("F5")
    p.wait_for_function(PRES)
    p.keyboard.press("p")
    stroke(p)
    pp.wait_for_function("document.querySelectorAll('#pink path').length === 1")
    p.keyboard.press("c")
    pp.wait_for_function("document.querySelectorAll('#pink path').length === 0")
    assert not pp.errors


def test_keep_ink_is_one_undo_step_and_renders_as_a_shape(open_deck):
    p = start(open_deck)
    p.keyboard.press("p")
    stroke(p)
    p.keyboard.press("h")
    stroke(p, 300, 600, 700, 700)
    p.wait_for_function(f"{N} === 2")
    p.mouse.click(1000, 600, button="right")
    p.click(".pmenu >> text=Keep ink on slide")
    p.wait_for_function("document.querySelectorAll('#stage .slot svg path[d]').length === 2")
    assert p.evaluate(
        "[...document.querySelectorAll('#stage .slot svg path')].map(n => n.getAttribute('d')[0])"
    ) == [
        "M",
        "M",
    ]
    p.keyboard.press("Escape")
    p.keyboard.press("Escape")
    p.wait_for_function(f"!{PRES}")
    p.keyboard.press("Control+z")
    p.wait_for_function(
        "document.querySelectorAll('#stage .slot svg path[d]').length === 0"
    )  # both items in one step
