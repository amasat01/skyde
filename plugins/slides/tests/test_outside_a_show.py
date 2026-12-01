"""Slide Show > Share, Slide Show > Record and View > Magnify, used while editing."""

import re

from helpers import PRES, VIEW, at, click_item, op, ready, selected_blocks, tab
from test_recording import STUB

DECK = """---
title: Talk
---
# One

::: block {#b x=10 y=40 w=28 h=15}
text
:::

---

# Two

---

# Three
"""
SHARING = "document.querySelector('.deck-root').classList.contains('sharing')"
RECORDING = "document.querySelector('.deck-root').classList.contains('recording')"
VP = "document.getElementById('viewport').style.transform"


def editing(open_deck):
    """The editor open on DECK with the share question reset."""
    return ready(op(open_deck, DECK, **VIEW))


def share_from_the_ribbon(p, label):
    """Start sharing in `label` from Slide Show > Share, with no show."""
    tab(p, "slideshow").click("[data-command='slides.share']")
    click_item(p, label)
    p.wait_for_function(SHARING)


def share_urls(p):
    """The links the File > Share page shows, by role; the page is left again."""
    p.click("#tab-file")
    p.click('#bs-nav [data-page="slides.share"]')
    p.wait_for_selector("#bs-body .pv-share figure")
    found = {
        f.get_attribute("data-url").split("/")[3][0]: f.get_attribute("data-url")
        for f in p.query_selector_all("#bs-body .pv-share figure")
    }
    p.keyboard.press("Escape")
    p.wait_for_selector("#backstage", state="hidden")
    return found


def test_share_in_edit_follows_the_editor_slide_and_the_remote_moves_it(open_deck, start):
    p = editing(open_deck)
    share_from_the_ribbon(p, "Both")
    assert p.requested("share_start") and not p.evaluate(PRES)
    u = share_urls(p)
    assert set(u) == {"r", "v"}
    audience = start.phone(u["v"], 820, 1180)
    audience.wait_for_selector("#stage .slide h1")
    p.keyboard.press("ArrowRight")
    at(p, "2/3")
    audience.wait_for_function("document.querySelector('#stage h1')?.textContent === 'Two'")
    remote = start.phone(u["r"], 390, 844)
    remote.wait_for_function("document.getElementById('pos')?.textContent.startsWith('2 / 3')")
    remote.tap("#next")
    at(p, "3/3")
    assert not p.evaluate(PRES)


def test_share_from_the_ribbon_stops_from_its_menu(open_deck):
    p = editing(open_deck)
    share_from_the_ribbon(p, "Phone remote")
    tab(p, "slideshow").click("[data-command='slides.share']")
    click_item(p, "Stop sharing")
    p.wait_for_function(f"!{SHARING}")
    assert p.requested("share_stop")


def test_presenting_keeps_a_share_started_in_edit_without_asking_and_after_the_show(open_deck):
    p = editing(open_deck)
    share_from_the_ribbon(p, "Phone remote")
    p.keyboard.press("F5")
    p.wait_for_function(PRES)
    assert not p.query_selector(".pshare") and len(p.requested("share_start")) == 1
    p.keyboard.press("Escape")
    p.wait_for_function(f"!{PRES}")
    assert p.evaluate(SHARING) and not p.requested("share_stop")


def test_record_in_edit_marks_the_page_and_survives_a_show_end(open_deck):
    p = editing(open_deck)
    p.evaluate(STUB)
    tab(p, "slideshow").click("[data-command='slides.record']")
    p.wait_for_function(RECORDING)
    assert p.get_attribute("[data-command='slides.record']", "aria-pressed") == "true"
    p.keyboard.press("F5")
    p.wait_for_selector(".pshare")
    p.click(".pshare button[data-share=off]")
    p.wait_for_function(PRES)
    p.keyboard.press("Escape")
    p.wait_for_function(f"!{PRES}")
    assert p.evaluate(RECORDING)  # started outside the show: the show's end leaves it
    with p.expect_download() as d:
        p.click("[data-command='slides.record']")
    assert re.fullmatch(r".+-\d{4}-\d\d-\d\d\.webm", d.value.suggested_filename)
    assert not p.evaluate(RECORDING)


def test_a_recording_started_by_the_show_ends_with_it(open_deck):
    p = editing(open_deck)
    p.evaluate(STUB)
    p.keyboard.press("F5")
    p.wait_for_selector(".pshare")
    p.click(".pshare button[data-share=off]")
    p.wait_for_function(PRES)
    p.evaluate("document.querySelector('[data-act=record]').click()")
    p.wait_for_function(RECORDING)
    with p.expect_download():
        p.keyboard.press("Escape")
    p.wait_for_function(f"!{RECORDING}")


def test_magnify_arms_a_drag_zooms_the_stage_and_esc_returns(open_deck):
    p = editing(open_deck)
    tab(p, "view").click("[data-command='slides.magnify']")
    p.wait_for_selector(".zsel")
    p.mouse.move(300, 300)
    p.mouse.down()
    p.mouse.move(700, 520, steps=4)
    p.mouse.up()
    p.wait_for_function(f"{VP}.includes('scale(')")
    p.keyboard.press("Escape")
    p.wait_for_function(f"{VP} === ''")
    assert not p.query_selector(".zsel") and not p.evaluate(PRES)


def test_a_click_on_an_item_while_magnified_does_not_select_it(open_deck):
    p = editing(open_deck)
    tab(p, "view").click("[data-command='slides.magnify']")
    p.mouse.click(1000, 600)  # a click on the pick layer: 2x around the pointer
    p.wait_for_function(f"{VP}.includes('scale(')")
    p.click(".slot[data-block=b]", force=True)
    assert selected_blocks(p) == []
    p.keyboard.press("z")  # Z returns
    p.wait_for_function(f"{VP} === ''")
    p.click(".slot[data-block=b]")
    assert selected_blocks(p) == ["b"]


def test_a_magnified_stage_is_clipped_to_the_work_area(open_deck):
    p = ready(op(open_deck, DECK, reduced_motion="reduce", **VIEW))  # the zoom lands at once
    tab(p, "view").click("[data-command='slides.magnify']")
    p.mouse.click(1000, 600)
    p.wait_for_function(f"{VP}.includes('scale(')")
    box = p.evaluate(
        """() => {
          const area = document.querySelector('.deck-main'),
            a = area.getBoundingClientRect(),
            v = document.getElementById('viewport').getBoundingClientRect();
          return {
            clip: getComputedStyle(area).overflow,
            spills: v.left < a.left || v.right > a.right || v.top < a.top || v.bottom > a.bottom,
          };
        }"""
    )
    assert box == {"clip": "hidden", "spills": True}  # it needs the clip, and has it
