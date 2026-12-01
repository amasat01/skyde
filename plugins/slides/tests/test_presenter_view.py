"""The presenter window follows the show and drives it.

It also shows state that arrived before it opened.
"""

import time

from helpers import at, open_presenter

DECK = """# One
<!-- notes for one -->

---

# Two
```{code-cell} python
:id: a
x = 1
```
<!-- notes for two
second line -->

---

# Three
```{code-cell} python
:id: b
y = 2
```
"""


def test_presenter_follows_and_drives(open_deck, rig):
    p = open_deck(DECK)
    p.keyboard.press("ArrowRight")
    at(p, "2/3")
    pp = open_presenter(p)
    assert "window=slides.presenter" in pp.url and at(pp, "2/3")
    assert pp.inner_text("#pv-cur h1") == "Two" and pp.inner_text("#pv-next h1") == "Three"
    assert pp.inner_text("#notes") == "notes for two\nsecond line" and "x = 1" in pp.inner_text(
        "#pv-cur"
    )
    assert pp.inner_text("#timer").count(":") == 1
    p.keyboard.press("ArrowRight")
    at(pp, "3/3")  # main drives presenter
    assert pp.inner_text("#pv-cur h1") == "Three" and pp.locator("#pv-next .slide").count() == 0
    pp.keyboard.press("Home")
    at(p, "1/3")  # presenter drives main
    p.wait_for_function("document.querySelector('.slide h1')?.textContent === 'One'")
    assert pp.inner_text("#notes") == "notes for one"
    assert (
        not [o for o in rig.ops if o["op"] != "watch_files"] and pp.errors == [] and p.errors == []
    )  # presenter opened no session


def test_cockpit_shows_a_state_that_arrived_before_the_deck(open_deck):

    p = open_deck(DECK)
    p.click("#pill")
    p.click("#connect")
    p.wait_for_selector("#status:has-text('idle')")
    p.context.route(
        "**/plugins/slides/api/deck*", lambda r: (time.sleep(0.8), r.continue_())
    )  # the presenter window's deck arrives after its hello
    pp = open_presenter(p)
    pp.wait_for_function(
        "document.querySelector('#pv-state')?.textContent === 'idle'", timeout=5000
    )
