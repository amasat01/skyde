"""Tests of QR style: the three layers (theme, deck key, item).

They also cover the style panel and the cockpit using the resolved style.
"""

from helpers import open_presenter, save, until

ITEM = "```{qr}\n:for: remote\n:x: 60\n:y: 15\n:w: 28\n:h: 50\n```\n"


DECK = "# One\n\ntext\n\n" + ITEM


PRES = "document.querySelector('.deck-root').classList.contains('presenting')"


STYLE = "document.querySelector('.slot[data-qr] .qrlive svg')?.dataset.qrStyle"


def live(p, deck):
    p.evaluate("window.__skydeTest.present('remote')")
    p.wait_for_function(PRES)
    p.wait_for_selector(".slot[data-qr][data-live] svg")
    return p.evaluate(STYLE)


def test_layers_theme_then_deck_then_item(open_deck, rig):
    p = open_deck(DECK, viewport={"width": 1600, "height": 900})
    assert live(p, DECK) == "rounded rounded"  # the theme default (rounded radius tokens)
    p.keyboard.press("Escape")
    p = open_deck(
        "---\nqr: style=bars eye=leaf\n---\n" + DECK, viewport={"width": 1600, "height": 900}
    )
    assert live(p, "") == "bars leaf"  # the deck key
    p.keyboard.press("v")
    p.wait_for_selector(".pv-share figure svg")
    assert (
        p.evaluate("document.querySelector('.pv-share figure svg').dataset.qrStyle") == "bars leaf"
    )  # the cockpit uses it too
    p.keyboard.press("Escape")
    p = open_deck(
        "---\nqr: style=bars eye=leaf\n---\n"
        + DECK.replace(":for: remote", ":for: remote\n:style: dots"),
        viewport={"width": 1600, "height": 900},
    )
    assert live(p, "") == "dots leaf"  # the item wins


def test_panel_changes_are_single_undo_steps_default_and_reset(open_deck, rig):
    p = open_deck(DECK, viewport={"width": 1600, "height": 900})
    p.click(".slot[data-qr]", button="right")
    p.get_by_text("QR style…").click()
    p.wait_for_selector(".qrpanel .qp-prev svg")
    p.click(".qrpanel .qp-sw[data-v=dots]")
    p.click(".qrpanel .qp-sw[data-v=circle]")
    t = save(p, rig)
    assert ":style: dots" in t and ":eye: circle" in t
    assert (
        p.evaluate("document.querySelector('.qrpanel .qp-prev svg').dataset.qrStyle")
        == "dots circle"
    )
    p.click(".qrpanel .qp-col[data-k=fg]")
    p.click("#fmt-tabs [data-t=grad]")
    p.click("#gr-ok")
    until(
        lambda: ":fg: linear-gradient(90deg, #ff0000, #0000ff)" in save(p, rig)
    )  # the editor's colour panel, Gradient tab
    assert p.is_hidden("#fmt-panel")
    p.click(".qrpanel >> text=Use as deck default")
    t = save(p, rig)
    assert "qr: style=dots eye=circle fg=linear-gradient(90deg, #ff0000, #0000ff)" in t
    p.click(".qrpanel >> text=Reset to theme")
    t = save(p, rig)
    assert ":style:" not in t and ":eye:" not in t and ":fg:" not in t and "qr: style=dots" in t
    p.keyboard.press("ControlOrMeta+z")
    t = save(p, rig)
    assert ":style: dots" in t and ":eye: circle" in t  # Reset was ONE undo step
    p.select_option(".qrpanel select >> nth=1", "label")
    assert ":frame: label" in save(p, rig)


def test_presenter_window_draws_the_qr_in_the_resolved_style(open_deck):

    p = open_deck(
        "---\nqr: style=bars eye=leaf\n---\n" + DECK, viewport={"width": 1600, "height": 900}
    )
    pp = open_presenter(p)
    p.bring_to_front()
    p.evaluate("window.__skydeTest.present('remote')")
    pp.wait_for_selector(".pv-share figure svg")
    assert (
        pp.evaluate("document.querySelector('.pv-share figure svg').dataset.qrStyle") == "bars leaf"
        and not pp.errors
    )  # deck layer, not the theme default
    pp.close()
    p2 = open_deck(
        DECK.replace(":for: remote", ":for: remote\n:style: dots"),
        viewport={"width": 1600, "height": 900},
    )
    pq = open_presenter(p2)
    p2.bring_to_front()
    p2.evaluate("window.__skydeTest.present('remote')")
    pq.wait_for_selector(".pv-share figure svg")
    pq.wait_for_function(
        "document.querySelector('.pv-share figure svg')?.dataset.qrStyle === 'dots rounded'"
    )  # item over theme


def test_escape_and_the_close_button_close_the_qr_panel(open_deck):
    p = open_deck(DECK, viewport={"width": 1600, "height": 900})
    for close in (lambda: p.keyboard.press("Escape"), lambda: p.click(".qrpanel .qp-head button")):
        p.click(".slot[data-qr]", button="right")
        p.get_by_text("QR style…").click()
        p.wait_for_selector(".qrpanel")
        close()
        p.wait_for_selector(".qrpanel", state="detached")
    assert p.errors == []
