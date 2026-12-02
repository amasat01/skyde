"""Sections in the panel and the summary slide's tiles."""

from helpers import VIEW, click_item, ready, save, tab

PRES = "document.querySelector('.deck-root').classList.contains('presenting')"


SEC = """---
section: Intro
---
# Welcome

---
hide: true
---
# Backup

---
section: Details
---
# Deep dive

---
summary: true
---
# Overview
"""


def test_sections_in_the_panel_fold_and_edit(open_deck, rig):
    p = ready(open_deck(SEC, **VIEW))
    assert p.eval_on_selector_all("#thumbs .sec", "e => e.map((x) => x.textContent.trim())") == [
        "▾ Intro",
        "▾ Details",
    ]
    assert p.locator("#thumbs .th.dim").count() == 1  # the hide: true slide
    p.click("#thumbs .sec[data-n=Intro]")
    assert p.locator("#thumbs .th:visible").count() == 2 and p.inner_text(
        "#thumbs .sec[data-n=Intro]"
    ).startswith("▸")
    p.click("#thumbs .sec[data-n=Intro]")
    assert p.locator("#thumbs .th:visible").count() == 4
    p.click("#thumbs .th >> nth=3")
    tab(p, "home").click("[data-command='slides.section']")
    click_item(p, "Add section here…")
    p.fill("#ask-in", "Wrap up")
    p.keyboard.press("Enter")
    p.wait_for_selector("#dirty:not([hidden])")  # the edit has been applied
    assert "section: Wrap up" in save(p, rig)
    p.click("#thumbs .sec[data-n='Details']", button="right")
    click_item(p, "Rename section")
    p.fill("#ask-in", "Core")
    p.keyboard.press("Enter")
    p.wait_for_selector("#dirty:not([hidden])")  # the edit has been applied
    assert "section: Core" in save(p, rig)
    p.click("#thumbs .sec[data-n='Core']", button="right")
    click_item(p, "Remove section")
    t = save(p, rig)
    assert "Core" not in t and "Wrap up" in t


def test_summary_slide_tiles_jump_while_presenting(open_deck):
    p = ready(open_deck(SEC, **VIEW))
    p.click("#thumbs .th >> nth=3")
    p.wait_for_selector(".slide .summary .tile")
    assert p.eval_on_selector_all(".summary .tile > b", "t => t.map((x) => x.textContent)") == [
        "Intro",
        "Details",
    ]
    assert p.locator(".summary .tile .pv-frame .slide").count() == 2
    # a ResizeObserver scales the tile preview after layout: wait for the scale, not for the tile
    p.wait_for_function(
        "document.querySelector('.summary .tile .pv-frame .slide')"
        "?.style.transform.startsWith('scale(')"
    )
    p.keyboard.press("F5")
    p.wait_for_function(PRES)
    p.click(".summary .tile >> nth=1")
    p.wait_for_function("document.querySelector('#pos')?.textContent.startsWith('3/')")


def test_thumbnails_follow_the_panels_width_when_it_changes(open_deck):
    p = ready(open_deck(SEC, **VIEW))
    read = (
        "(() => { const f = document.querySelector('#thumbs .th .tb'); const pv ="
        " f.root.firstChild.firstChild; return [parseFloat(pv.style.transform.slice(6)),"
        " f.clientWidth / pv.offsetWidth]; })()"
    )
    p.evaluate("document.getElementById('thumbs').style.width = '120px'")
    p.wait_for_function(
        f"(() => {{ const [got, want] = {read}; return Math.abs(got - want) < 0.001; }})()"
    )
    p.evaluate("document.getElementById('thumbs').style.width = '260px'")
    p.wait_for_function(
        f"(() => {{ const [got, want] = {read}; return Math.abs(got - want) < 0.001; }})()"
    )
