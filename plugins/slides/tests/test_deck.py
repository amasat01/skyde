"""Tests of loading and showing a deck.

They cover slide hash, layouts, shared cells, transitions, gauges and highlight contrast.
"""

import json
import pathlib

from helpers import VIEW, at, drag, open_edit, open_rig_page, position, ratio, settle, sheet, tab

DECK = """# One

---

# Shared
```{code-cell} python
:id: s
ticker
```

---
layout: two-cols
---
# Shared
::left::
![](fig.png)
::right::
```{code-cell} python
:id: s
ticker
```

---
layout: bogus
---
# Gauges
```{gauges}
```
<!-- last notes -->
"""
DEMO = pathlib.Path(__file__).resolve().parents[3] / "examples" / "demo.md"


def test_a_deck_loads_at_its_first_slide_and_arrow_keys_move_the_hash(open_deck):
    p = open_deck(DECK)
    assert at(p, "1/4") == "1/4" and p.url.endswith("#/1") and p.inner_text(".slide h1") == "One"
    p.keyboard.press("ArrowRight")
    assert at(p, "2/4") == "2/4" and p.url.endswith("#/2")
    p.keyboard.press("PageDown")
    assert at(p, "3/4") == "3/4"
    p.keyboard.press("Space")
    assert at(p, "4/4") == "4/4"
    p.keyboard.press("ArrowRight")
    assert at(p, "4/4") == "4/4"
    p.keyboard.press("ArrowLeft")
    assert at(p, "3/4") == "3/4"
    p.keyboard.press("PageUp")
    assert at(p, "2/4") == "2/4"
    p.keyboard.press("End")
    assert at(p, "4/4") == "4/4"
    p.keyboard.press("Home")
    assert at(p, "1/4") == "1/4"
    p.keyboard.press("End")
    at(p, "4/4")
    p.reload()
    p.wait_for_selector(".slide")
    assert at(p, "4/4") == "4/4"
    assert p.errors == []


def test_deck_hash_start_and_img_src(open_deck, rig):
    p = open_deck(DECK)
    p.evaluate("location.hash = '#/3'")
    p.wait_for_function("document.querySelector('#pos')?.textContent == '3/4'")
    assert p.get_attribute(".slide img", "src") == f"/files/fig.png?token={rig.token}"
    assert p.evaluate("document.querySelector('.slide').dataset.layout") == "two-cols"


def test_deck_unknown_layout_warns(open_deck):
    p = open_deck(DECK)
    msgs = []
    p.on("console", lambda m: msgs.append(m.text))
    p.reload()
    p.wait_for_selector(".slide")
    assert any('unknown layout "bogus"' in m for m in msgs)


def test_deck_blank_without_deck(page):
    assert page.locator(".slide .cell").count() == 1 and position(page) == "1/1"


def test_a_blank_start_is_an_untitled_deck_whose_first_save_asks_for_a_name(browser, rig):
    p = browser.new_page(**VIEW)
    open_rig_page(p, rig)  # the rig opens no deck
    slot = ".slot:has(.cell)"
    p.wait_for_selector(slot)
    p.hover(slot)
    drag(p, slot + " .grip", 60, 40)  # a cell moves by its grip
    p.wait_for_selector("#dirty", state="visible")  # moving its cell is an edit
    p.keyboard.press("ControlOrMeta+s")
    p.wait_for_selector("#ask[open]")
    assert p.input_value("#ask-in") == "Untitled.md"
    chosen = pathlib.Path(rig.dir.name, "fresh")  # no folder is open: a full path, ".md" added
    p.fill("#ask-in", str(chosen))
    p.keyboard.press("Enter")
    p.wait_for_function("document.querySelector('#file')?.textContent === 'fresh.md'")
    saved = chosen.with_suffix(".md").read_text()
    assert "```{code-cell} python" in saved and ":x:" in saved  # the cell, at its new place
    p.close()


def test_deck_shared_cell_same_node_and_streaming(open_deck):
    p = open_deck(DECK)
    sheet(p)
    p.click("#connect")
    p.wait_for_selector("#status:has-text('idle')")
    p.keyboard.press("ArrowRight")
    settle(p)
    p.evaluate("document.querySelector('[data-cell=s]').__mark = 'live'")
    p.click(".cell .run")
    p.wait_for_selector(".cell .out pre")
    p.evaluate("document.activeElement.blur()")
    n0 = p.locator(".cell .out pre").inner_text().count("tick")
    # the output grows while the cell moves between slides: collect the tick count at every change
    # of the output
    p.evaluate(
        "window.__ticks = []; new MutationObserver(() => "
        "__ticks.push(document.querySelector('.cell .out pre').textContent.split('tick').length - "
        "1))"
        ".observe(document.querySelector('.cell .out'), { subtree: true, childList: true, "
        "characterData: true })"
    )
    p.keyboard.press("ArrowRight")  # slide 3: same cell id, moves into the right column
    p.wait_for_function("window.__ticks.length >= 8")
    seen = p.evaluate("window.__ticks")
    assert p.evaluate("document.querySelector('[data-cell=s]').__mark") == "live"
    assert seen == sorted(seen) and seen[-1] > n0 and p.locator("[data-cell=s]").count() == 1
    assert (
        p.evaluate("document.querySelector('[data-cell=s]').closest('.region').dataset.region")
        == "right"
    )
    p.keyboard.press("ArrowLeft")
    settle(p)  # and back: still the same node
    assert p.evaluate("document.querySelector('[data-cell=s]').__mark") == "live"
    tab(p, "code")
    p.click("#interrupt")
    p.wait_for_selector(".cell[data-status=aborted]")


def test_deck_view_transition_names(open_deck):
    p = open_deck(DECK)

    def name(sel):
        return p.evaluate(f"getComputedStyle(document.querySelector('{sel}')).viewTransitionName")

    p.keyboard.press("ArrowRight")
    settle(p)
    h2, c2 = name(".slide h1"), name("[data-cell=s]")
    p.keyboard.press("ArrowRight")
    settle(p)
    assert name(".slide h1") == h2 != "none" and name("[data-cell=s]") == c2 == "c-s"
    assert name(".slide img").startswith("i") and p.evaluate("!!document.startViewTransition")


def test_deck_keys_ignored_in_editor(open_deck):
    p = open_deck(DECK)
    p.keyboard.press("ArrowRight")
    settle(p)
    p.click(".cell .cm-content")
    p.keyboard.type("g c ")
    p.keyboard.press("ArrowRight")
    assert position(p) == "2/4" and p.locator("#overlay .gauges").count() == 0
    assert "chrome-off" not in p.evaluate("document.body.className")
    p.keyboard.press("Escape")
    p.keyboard.press("ArrowRight")
    assert at(p, "3/4") == "3/4"


def test_deck_gauge_overlay_slot_and_chrome(open_deck):
    p = open_deck(DECK)
    p.keyboard.press("g")
    p.wait_for_selector("#overlay .gauges")
    p.keyboard.press("End")
    settle(p)
    assert (
        p.locator(".slot .gauges").count() == 1 and p.locator(".gauges").count() == 1
    )  # same node, now in the slot
    p.keyboard.press("Home")
    settle(p)
    assert p.locator("#overlay .gauges").count() == 1
    p.keyboard.press("g")
    p.wait_for_selector("#overlay .gauges", state="detached")
    p.keyboard.press("c")
    p.wait_for_function("document.querySelector('#top').getBoundingClientRect().bottom <= 0")
    p.hover("#hot")
    p.wait_for_function("document.querySelector('#top')?.getBoundingClientRect().bottom > 0")
    p.mouse.move(400, 400)
    p.keyboard.press("c")
    p.wait_for_function("document.querySelector('#top').getBoundingClientRect().bottom > 0")


def test_deck_highlight_contrast_and_wrap(open_deck):
    p = open_deck("```{code-cell} python\n```\n", viewport={"width": 1600, "height": 900})
    p.click(".cell .cm-content")
    p.keyboard.type("def f(): return 'a' # note\n")
    p.keyboard.type("x = " + "1 + " * 200 + "1")
    bg = p.evaluate("getComputedStyle(document.querySelector('.cell')).backgroundColor")
    for word in ["def", "'a'", "# note"]:
        col = p.evaluate(
            (
                "w => { for (const s of document.querySelectorAll('.cm-line span')) if "
                "(s.textContent === w) return getComputedStyle(s).color; }"
            ),
            word,
        )
        assert col and ratio(col, bg) >= 4.5, (word, col, bg)
    assert p.evaluate(
        (
            "(() => { const s = document.querySelector('.cm-scroller'); return s.scrollWidth <= "
            "s.clientWidth + 1; })()"
        )
    )


def test_deck_demo_loads_every_layout(open_deck):
    p = open_deck(DEMO.read_text())
    layouts = []
    for _ in range(6):
        layouts.append(p.evaluate("document.querySelector('.slide').dataset.layout"))
        p.keyboard.press("ArrowRight")
        settle(p)
    assert (
        layouts == ["title", "default", "two-cols", "code", "default", "default"] and p.errors == []
    )
    assert at(p, "6/6") == "6/6" and p.locator(".slot .gauges").count() == 1


def test_the_deck_builds_its_whole_work_area_inside_its_home_view_box(open_deck):
    p = open_edit(open_deck, "# A\n")
    for part in ("viewport", "canvas", "notes-pane", "fmt-grip", "fmt", "overlay", "file-in"):
        assert p.locator(f".home-view[data-plugin=slides] > .deck-root #{part}").count() == 1
    assert p.locator("#work > :is(#fmt, #fmt-grip), #center > #notes-pane").count() == 0


def test_in_the_app_window_the_first_save_asks_finders_save_panel(browser, rig):
    chosen, asked = pathlib.Path(rig.dir.name, "talk.md"), []

    def save_panel(route):
        asked.append(json.loads(route.request.post_data))
        route.fulfill(json={"path": str(chosen)})

    p = browser.new_page(**VIEW)
    p.add_init_script("window.skydeAppWindow = true;")
    p.route("**/api/app/pick*", save_panel)
    for chrome_route in ("menu", "icon", "log", "fonts"):
        p.route(f"**/api/app/{chrome_route}*", lambda r: r.fulfill(status=204))
    open_rig_page(p, rig)
    p.keyboard.press("ControlOrMeta+s")
    p.wait_for_function("document.querySelector('#file')?.textContent === 'talk.md'")
    assert asked == [
        {"kind": "save", "title": "Save the deck", "name": "Untitled.md", "extensions": ["md"]}
    ]
    assert chosen.read_text().startswith("---\ncells: editor\n---\n```{code-cell} python")
    p.close()


def test_a_decks_gauges_rectangle_places_the_overlay_inside_the_slide(open_deck):
    p = open_deck("---\ngauges: 3 94 36 4.5\n---\n# One\n\n---\n\n# Two\n", **VIEW)
    p.wait_for_selector(".slide .gauges-float .gauges")  # on from the start, inside the slide
    assert p.locator("#overlay .gauges").count() == 0
    stage, box = p.locator("#stage").bounding_box(), p.locator(".gauges-float").bounding_box()
    # the rectangle is a share of the slide: 3 % across, 94 % down, 36 % wide
    assert abs((box["x"] - stage["x"]) / stage["width"] - 0.03) < 0.005
    assert abs((box["y"] - stage["y"]) / stage["height"] - 0.94) < 0.005
    assert abs(box["width"] / stage["width"] - 0.36) < 0.005
    p.keyboard.press("ArrowRight")
    p.wait_for_selector(".slide .gauges-float .gauges")  # follows to the next slide
    p.keyboard.press("g")
    p.wait_for_selector(".gauges-float .gauges", state="detached")  # G switches it off


def test_without_a_gauges_rectangle_the_overlay_keeps_the_corner(open_deck):
    p = open_deck("# One\n", **VIEW)
    p.keyboard.press("g")
    p.wait_for_selector("#overlay .gauges")
    assert p.locator(".gauges-float").count() == 0


def test_the_gauges_key_picks_the_style_and_the_dial_size(open_deck):
    p = open_deck("---\ngauges: 3 90 50 6 style=compact size=30\n---\n# One\n", **VIEW)
    p.wait_for_selector('.gauges-float[data-style="compact"] .gauges')
    assert (
        p.evaluate(
            "getComputedStyle(document.querySelector('.gauges-float')).getPropertyValue('--dial')"
        )
        == "30px"
    )
    assert p.locator(".gauges-float .gauge .arc").first.is_hidden()  # numbers only, no dial
    p = open_deck("---\ngauges: 3 70 60 24 style=full\n---\n# One\n", **VIEW)
    p.wait_for_selector('.gauges-float[data-style="full"] .gauges')
    assert p.locator(".gauges-float .gauge .arc").first.is_visible()
