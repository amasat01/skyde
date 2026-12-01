"""Zooming into the slide while presenting."""

from helpers import open_presenter

DECK = "# One\n\nsome text on the stage\n\n---\n\n# Two\n"


PRES = "document.querySelector('.deck-root').classList.contains('presenting')"


VP = "document.getElementById('viewport').style.transform"


def start(open_deck, **kw):
    p = open_deck(DECK, viewport={"width": 1600, "height": 900}, **kw)
    p.keyboard.press("F5")
    p.wait_for_function(PRES)
    return p


def scale(p, sel="#viewport"):
    return p.evaluate(
        (
            "s => { const t = document.querySelector(s).style.transform; const m = "
            "/scale\\(([\\d.]+)\\)/.exec(t); return m ? +m[1] : 1; }"
        ),
        sel,
    )


def test_drag_zooms_and_z_returns(open_deck):
    p = start(open_deck, reduced_motion="reduce")
    p.keyboard.press("z")
    p.wait_for_selector(".zsel")
    p.mouse.move(200, 200)
    p.mouse.down()
    p.mouse.move(600, 420)
    p.mouse.up()
    p.wait_for_function(f"{VP} !== ''")
    assert 2 < scale(p) < 4.5  # 1600x900 viewport, a 400x220 region
    assert (
        p.evaluate("getComputedStyle(document.getElementById('viewport')).transitionDuration")
        == "0s"
    )  # reduced motion: instant
    p.keyboard.press("z")
    p.wait_for_function(f"{VP} === ''")
    assert not p.query_selector(".zsel") and p.evaluate(PRES)  # Z returns, the show goes on


def test_click_is_2x_and_esc_returns_before_ending_the_show(open_deck):
    p = start(open_deck)
    p.keyboard.press("z")
    p.mouse.click(800, 450)
    p.wait_for_function(f"{VP} !== ''")
    assert abs(scale(p) - 2) < 0.01
    p.keyboard.press("Escape")
    p.wait_for_function(f"{VP} === ''")
    assert p.evaluate(PRES)
    p.keyboard.press("z")
    p.keyboard.press("Escape")
    assert not p.query_selector(".zsel") and p.evaluate(PRES)  # Esc also cancels the pick
    p.keyboard.press("Escape")
    p.wait_for_function(f"!{PRES}")


def test_presenter_window_mirrors_the_zoom(open_deck):
    p = open_deck(DECK, viewport={"width": 1600, "height": 900})
    pp = open_presenter(p)
    p.bring_to_front()
    p.keyboard.press("F5")
    p.wait_for_function(PRES)
    # the stage is refitted to the (fullscreen) viewport: its scale --s equals what the viewport
    # size dictates
    p.wait_for_function(
        (
            "(() => { const v = document.getElementById('viewport'); const s = "
            "parseFloat(v.style.getPropertyValue('--s')); return Math.abs(s - "
            "Math.min(v.clientWidth / 1920, v.clientHeight / 1080)) < 1e-6; })()"
        )
    )
    p.keyboard.press("z")
    p.mouse.click(800, 450)
    pp.wait_for_function(
        (
            "(() => { const m = "
            "/scale\\(([\\d.]+)\\)/.exec(document.getElementById('pv-cur').style.transform); "
            "return m && Math.abs(m[1] - 2) < 0.01; })()"
        )
    )
    p.keyboard.press("Escape")
    pp.wait_for_function("document.getElementById('pv-cur')?.style.transform === ''")
    assert not p.errors and not pp.errors
