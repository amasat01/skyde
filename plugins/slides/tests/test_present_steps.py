"""Presenting with steps: reveal order, step keys and the next-slide preview."""

from helpers import connect, go, open_presenter, position, roundtrip, until

DECK = """# Steps
::: block {#list x=10 y=30 w=60 build=items}
- one
- two
- three
:::
::: block {#late x=10 y=70 w=40 step=2}
late text
:::
```{code-cell} python
:id: hl
:highlight: 1-2|3
:x: 60
:y: 30
:w: 35
:h: 25
a = 1
b = 2
c = 3
d = 4
```

---

# Second
```{code-cell} python
:id: auto
:run: enter
stream
```

---

# Third
```{code-cell} python
:id: pre
:run: enter
stream
```
"""


PRES = "document.querySelector('.deck-root').classList.contains('presenting')"


VIS = "(s) => !document.querySelector(s).classList.contains('unrevealed')"


def start(open_deck, text=DECK):
    p = open_deck(text, viewport={"width": 1600, "height": 900})
    connect(p)
    p.keyboard.press("F5")
    p.wait_for_function(PRES)
    return p


def shown(p, sel):
    return p.evaluate(VIS, sel)


def at_slide(p, want):
    p.wait_for_function("w => document.querySelector('#pos')?.textContent.startsWith(w)", arg=want)


def test_steps_build_highlight_and_navigation(open_deck):
    p = start(open_deck)
    assert (
        [shown(p, f"li:nth-child({i})") for i in (1, 2, 3)] == [False] * 3
        and not shown(p, "[data-block=late]")
        and position(p) == "1/3 \u00b7 0/3"
    )
    go(p, "ArrowRight", "1/3 \u00b7 1/3")
    assert shown(p, "li:nth-child(1)") and not shown(p, "li:nth-child(2)")
    go(p, "ArrowRight", "1/3 \u00b7 2/3")
    assert shown(p, "li:nth-child(2)") and shown(
        p, "[data-block=late]"
    )  # step=2 appears with item two
    go(p, " ", "1/3 \u00b7 3/3")
    assert shown(p, "li:nth-child(3)")
    for want in ("2/3", "1/3", "0/3"):
        go(p, "ArrowLeft", f"1/3 \u00b7 {want}")

    # highlight: group 1 (lines 1-2) on the cell's first click (step 1), group 2 on step 2, normal
    # after the last group
    def dim():
        return p.eval_on_selector_all(
            ".cell .cm-line", "ls => ls.map((l) => l.classList.contains('dim'))"
        )

    assert dim() == [False] * 4
    go(p, "ArrowRight", "1/3 \u00b7 1/3")
    assert dim() == [False, False, True, True]
    go(p, "ArrowRight", "1/3 \u00b7 2/3")
    assert dim() == [True, True, False, True]
    go(p, "ArrowRight", "1/3 \u00b7 3/3")
    assert dim() == [False] * 4
    p.keyboard.press("ArrowRight")
    at_slide(p, "2/3")  # steps exhausted: next slide at step 0
    go(p, "ArrowLeft", "1/3 \u00b7 3/3")
    assert shown(p, "li:nth-child(3)")  # backwards enters at the last step
    p.keyboard.press("Escape")
    p.wait_for_function(f"!({PRES})")
    assert p.eval_on_selector_all(".unrevealed", "e => e.length") == 0  # Edit mode shows everything


def test_click_advances_and_edit_mode_badge(open_deck):
    p = open_deck(DECK, viewport={"width": 1600, "height": 900})
    connect(p)
    assert (
        p.inner_text("#pos") == "1/3"
        and p.evaluate(
            "getComputedStyle(document.querySelector('[data-block=late]'), '::before').content"
        )
        == '"2"'
    )
    p.keyboard.press("F5")
    p.wait_for_function(PRES)
    p.mouse.click(800, 800)
    assert position(p) == "1/3 · 1/3"


def test_run_on_enter_once_and_prerun(open_deck, rig):
    p = start(open_deck, DECK.replace("---\n\n# Second", "---\n\n# Second"))

    def ex():
        return [o["cell"] for o in rig.ops if o["op"] == "execute"]

    assert ex() == []
    for want in ("1", "2", "3"):
        go(p, "ArrowRight", f"1/3 \u00b7 {want}/3")
    p.keyboard.press("ArrowRight")
    at_slide(p, "2/3")
    until(lambda: ex() == ["slides.auto"])
    for want in ("3", "2", "1", "0"):
        go(p, "ArrowLeft", f"1/3 \u00b7 {want}/3")
    for want in ("1", "2", "3"):
        go(p, "ArrowRight", f"1/3 \u00b7 {want}/3")
    p.keyboard.press("ArrowRight")
    at_slide(p, "2/3")
    roundtrip(p)  # whatever the page sent on entering slide 2 has reached the host
    assert ex() == ["slides.auto"]  # once per show


def test_prerun_queues_the_next_slides_enter_cells(open_deck, rig):
    p = start(open_deck, "---\nprerun: true\n---\n" + DECK)

    def ex():
        return [o["cell"] for o in rig.ops if o["op"] == "execute"]

    until(lambda: ex() == ["slides.auto"])  # queued while still on slide 1
    for want in ("1", "2", "3"):
        go(p, "ArrowRight", f"1/3 \u00b7 {want}/3")
    p.keyboard.press("ArrowRight")
    at_slide(p, "2/3")
    roundtrip(p)
    assert ex().count("slides.auto") == 1  # not re-run on entering slide 2


def test_presenter_window_shows_next_step(open_deck):

    p = open_deck(DECK, viewport={"width": 1600, "height": 900})
    connect(p)
    pp = open_presenter(p)
    p.keyboard.press("F5")
    p.wait_for_function(PRES)
    p.keyboard.press("ArrowRight")
    pp.wait_for_function("document.querySelector('#pv-pos')?.textContent.includes('1/3')")
    assert (
        pp.locator("#pv-cur .unrevealed").count() >= 2
        and pp.locator("#pv-next .slide h1").inner_text() == "Steps"
    )
    assert (
        pp.locator("#pv-next .unrevealed").count() == 1
    )  # one more step shown: only item three is still hidden
    pp.keyboard.press("ArrowRight")
    p.wait_for_function("document.querySelector('#pos')?.textContent.includes('2/3')")


def test_fast_presses_never_skip_or_repeat(open_deck):
    p = start(
        open_deck
    )  # a clicker double-press: keys arrive while a slide's view transition is still running
    for _ in range(5):
        p.keyboard.press("ArrowRight")  # 3 steps, slide 2, slide 3
    at_slide(p, "3/3")
    for _ in range(3):
        p.keyboard.press("ArrowLeft")  # slide 2, slide 1 at its last step, one step back
    p.wait_for_function("document.querySelector('#pos')?.textContent === '1/3 · 2/3'")
