"""The left icon bar and side panel: view switching, collapse, width, outline and the gear."""

import pytest
from helpers import open_edit, tab, until

DECK = """---
section: Intro
---
# Welcome

---
---
# Second

---
section: Details
---
# Deep dive
"""
# the element each view puts in the panel, by the icon's view name
VIEW_ELEMENT = {
    "explorer": "#files",
    "search": "#search",
    "slides.slides": "#thumbs",
    "slides.outline": "#outline",
    "versions": "#v-versions",
    "slides.comments": "#comments",
    "slides.a11y": "#a11y",
}
ICON = "#ibar [data-view='{}']"


def page(open_deck):
    return open_edit(open_deck, DECK)


def shown(p):
    """The view elements that are visible, as view names."""
    return [v for v, sel in VIEW_ELEMENT.items() if p.is_visible(sel)]


def width(p):
    return p.evaluate("document.querySelector('#panel').offsetWidth")


@pytest.mark.parametrize("view", [v for v in VIEW_ELEMENT if v != "versions"])  # a workspace has it
def test_a_view_opens_from_its_icon_and_the_same_icon_collapses_the_panel(open_deck, view):
    p = page(open_deck)
    other = "slides.outline" if view == "slides.slides" else "slides.slides"
    p.click(ICON.format(other))  # a known state: another view open
    p.click(ICON.format(view))
    assert shown(p) == [view] and p.get_attribute(ICON.format(view), "aria-selected") == "true"
    assert p.inner_text("#pview-title").lower() == view.split(".")[-1].replace(
        "a11y", "accessibility"
    )
    p.click(ICON.format(view))
    assert p.is_hidden("#panel") and p.get_attribute(ICON.format(view), "aria-selected") == "false"
    assert p.errors == []


def test_the_open_view_and_the_width_survive_a_reload(open_deck):
    p = page(open_deck)
    p.click(ICON.format("slides.outline"))
    p.focus("#pgrip")
    before = width(p)
    p.keyboard.press("ArrowRight")
    p.keyboard.press("ArrowRight")
    assert width(p) == before + 32
    p.reload()
    p.wait_for_selector("#outline li")
    assert shown(p) == ["slides.outline"] and width(p) == before + 32
    p.click(ICON.format("slides.outline"))
    p.reload()
    p.wait_for_selector("#ibar")
    assert p.is_hidden("#panel")


def test_dragging_the_grip_sets_the_width_within_its_limits(open_deck):
    p = page(open_deck)
    box = p.locator("#pgrip").bounding_box()
    y = box["y"] + box["height"] / 2
    p.mouse.move(box["x"] + 3, y)
    p.mouse.down()
    p.mouse.move(box["x"] + 600, y)
    p.mouse.up()
    assert width(p) == 520
    p.mouse.move(p.locator("#pgrip").bounding_box()["x"] + 3, y)
    p.mouse.down()
    p.mouse.move(0, y)
    p.mouse.up()
    assert width(p) == 160


def test_the_icons_are_a_tablist_that_arrow_keys_walk(open_deck):
    p = page(open_deck)
    p.focus(ICON.format("slides.slides"))
    p.keyboard.press("ArrowDown")
    assert p.evaluate("document.activeElement.dataset.view") == "slides.outline"
    p.keyboard.press("End")
    assert p.evaluate("document.activeElement.dataset.view") == "slides.a11y"
    p.keyboard.press("ArrowDown")  # wraps to the first
    assert p.evaluate("document.activeElement.dataset.view") == "explorer"
    p.keyboard.press("Enter")
    assert shown(p) == ["explorer"]
    assert p.get_attribute("#ibar [role=tablist]", "aria-orientation") == "vertical"


def test_the_outline_groups_slides_under_sections_and_marks_the_current_one(open_deck):
    p = page(open_deck)
    p.click(ICON.format("slides.outline"))
    p.wait_for_selector("#outline .ol-slide")
    assert p.eval_on_selector_all("#outline .ol-sec > b", "e => e.map((x) => x.textContent)") == [
        "Intro",
        "Details",
    ]
    assert p.eval_on_selector_all("#outline .ol-slide", "e => e.map((x) => x.textContent)") == [
        "1. Welcome",
        "2. Second",
        "3. Deep dive",
    ]
    assert p.get_attribute("#outline .ol-slide >> nth=0", "aria-current") == "true"
    p.click("#outline .ol-slide >> nth=2")
    until(lambda: p.inner_text("#pos") == "3/3")
    until(lambda: p.get_attribute("#outline .ol-slide >> nth=2", "aria-current") == "true")
    assert p.get_attribute("#outline .ol-slide >> nth=0", "aria-current") == "false"


def test_the_ribbon_buttons_and_the_view_tab_drive_the_panel(open_deck):
    p = page(open_deck)
    tab(p, "review").click("[data-command='slides.comments']")
    assert shown(p) == ["slides.comments"]
    p.click("[data-command='slides.a11y']")
    assert shown(p) == ["slides.a11y"]
    tab(p, "view").click("#ptoggle")
    assert p.is_hidden("#panel") and p.is_visible("#ibar")
    p.click("#ptoggle")
    assert shown(p) == ["slides.a11y"]


def test_the_gear_opens_settings_and_presenting_hides_the_bar_and_panel(open_deck):
    p = page(open_deck)
    p.click("#appearance-btn")
    assert p.is_visible("#backstage") and p.is_visible("section[data-page=settings]")
    p.keyboard.press("Escape")
    p.keyboard.press("F5")
    until(
        lambda: p.evaluate("document.querySelector('.deck-root').classList.contains('presenting')")
    )
    assert p.is_hidden("#ibar") and p.is_hidden("#panel")


def test_the_default_width_grows_with_the_window_and_a_plain_deck_has_no_versions_icon(open_deck):
    narrow = open_deck(DECK, viewport={"width": 1280, "height": 800})
    narrow.wait_for_selector(".slide")
    wide = page(open_deck)
    assert width(narrow) == 180 and 240 <= width(wide) <= 260
    assert wide.is_hidden(ICON.format("versions"))


def test_a_long_slide_list_scrolls_inside_the_panel_and_the_app_bars_stay(open_deck):
    long_deck = "".join(f"---\n# Slide {i}\n\n" for i in range(40))
    p = open_edit(open_deck, long_deck)
    assert p.is_visible("#thumbs")  # the slides view is the panel's first view
    bars_top = p.evaluate("document.getElementById('top').getBoundingClientRect().top")
    p.hover("#thumbs")
    p.mouse.wheel(0, 600)
    until(lambda: p.evaluate("document.querySelector('#thumbs').scrollTop") > 0)
    thumbs_h, panel_h, page_scrolled, bars_after = p.evaluate(
        """() => [document.getElementById('thumbs').getBoundingClientRect().height,
                  document.getElementById('panel').getBoundingClientRect().height,
                  document.scrollingElement.scrollTop,
                  document.getElementById('top').getBoundingClientRect().top]"""
    )
    assert thumbs_h <= panel_h
    assert (page_scrolled, bars_after) == (0, bars_top)
