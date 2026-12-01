"""Tests of Prepare show, which runs cells.

It saves, checks, stops on error and fails the kernel row without a kernel.
"""

from helpers import VIEW, connect, tab

DECK = """---
title: x
---
# One
```{terminal}
:x: 10
:y: 40
:w: 80
:h: 40
```

---

# Two
```{media} fig*.png
:x: 10
:y: 30
:w: 40
:h: 40
```
```{code-cell} python
:id: c
:timeout: 5
:x: 55
:y: 30
:w: 40
:h: 30
print(1)
```
"""


def open_page(open_deck, deck=DECK, **kw):
    p = open_deck(deck, **VIEW, **kw)
    p.wait_for_selector(".slide")
    return p


def test_prepare_show_runs_cells_saves_and_checks(open_deck, rig):
    p = open_page(open_deck, DECK.replace("print(1)", "print(1)"))
    connect(p)
    p.host_event({"ev": "metrics", "cpu": {"pct": 1}, "gpus": [{"util": 3}]})
    tab(p, "slideshow")
    p.click("[data-command='slides.prepare']")
    p.wait_for_selector("#prep-rows li[data-s=ok]:has-text('Run cell c')")
    p.wait_for_function("!document.querySelector('#prep-start')?.disabled")

    def s(t):
        return p.get_attribute(f"#prep-rows li:has-text('{t}')", "data-s")

    assert [s(x) for x in ("Host", "Kernel", "Run cell c", "saved", "GPU", "Theme", "Fonts")] == [
        "ok"
    ] * 7 and s("Outputs folder") == "ok"  # hello.media says the outputs dir is there
    assert rig.saved and "ms" in p.inner_text("#prep-rows li:nth-child(1) .nt")
    p.click("#prep-start")
    p.wait_for_function("document.querySelector('.deck-root').classList.contains('presenting')")


def test_prepare_show_stops_on_error_and_continues_on_request(open_deck):
    p = open_page(open_deck, DECK.replace("print(1)", "error"))
    connect(p)
    tab(p, "slideshow")
    p.click("[data-command='slides.prepare']")
    p.wait_for_selector("#prep-rows li[data-s=err]")
    assert p.is_visible("#prep-continue") and p.is_disabled("#prep-start")
    p.click("#prep-continue")
    p.wait_for_function("!document.querySelector('#prep-start')?.disabled")
    assert (
        p.get_attribute("#prep-rows li:has-text('GPU')", "data-s") == "warn"
    )  # no metrics: a CPU-only host is only a warning


def test_prepare_show_without_a_kernel_fails_the_kernel_row(open_deck):
    q = open_page(open_deck)
    q.click("#pill")
    q.select_option("#host", "alpha")
    q.click("#pill")
    tab(q, "slideshow")
    q.click("[data-command='slides.prepare']")
    q.wait_for_selector("#prep-rows li[data-s=err]:has-text('Kernel')")
    assert q.is_disabled("#prep-start")
