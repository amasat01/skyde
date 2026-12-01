"""Navigating a show: the keys, the overview grid, help, hidden slides and the offline page."""

from helpers import connect, go, open_presenter, position, roundtrip, until

DECK = """# One
```{code-cell} python
:id: a
stream
```

---
hide: true
---

# Hidden

---
time: 30
transition: none
---

# Third

---

# Fourth
"""


PRES = "document.querySelector('.deck-root').classList.contains('presenting')"


def start(open_deck, text=DECK, **kw):
    p = open_deck(text, viewport={"width": 1600, "height": 900}, **kw)
    p.keyboard.press("F5")
    p.wait_for_function(PRES)
    return p


def test_hidden_slides_are_skipped_but_reachable_by_number(open_deck):
    p = start(open_deck)
    go(p, "ArrowRight", "3/4")
    go(p, "ArrowLeft", "1/4")  # the hidden slide 2 is skipped both ways
    p.keyboard.press("2")
    p.keyboard.press("Enter")
    p.wait_for_function(
        "document.querySelector('#pos').textContent.startsWith('2/4')"
    )  # number + Enter counts all slides
    p.keyboard.press("Escape")
    p.wait_for_function(f"!({PRES})")  # Esc ends the show (no overlay open)
    p.keyboard.press("F5")
    p.wait_for_function(PRES)
    assert position(p).startswith("2/4")


def test_grid_dims_hidden_and_jumps(open_deck):
    p = start(open_deck)
    p.keyboard.press("g")
    p.wait_for_selector(".pgrid .pth")
    assert (
        p.locator(".pgrid .pth").count() == 4
        and p.locator(".pgrid .pth.dim").count() == 1
        and p.eval_on_selector(".pgrid .pth.dim", "b => b.textContent").endswith("2")
    )
    p.click(".pgrid .pth.dim")
    p.wait_for_function("document.querySelector('#pos')?.textContent.startsWith('2/4')")
    assert p.locator(".pgrid").count() == 0
    p.keyboard.press("g")
    p.wait_for_selector(".pgrid")
    p.keyboard.press("Escape")
    assert p.locator(".pgrid").count() == 0 and p.evaluate(PRES)


def test_title_search_black_white_and_help(open_deck):
    p = start(open_deck)
    p.keyboard.press("Control+g")
    p.wait_for_selector("#pj-in")
    p.keyboard.type("fourth")
    p.keyboard.press("Enter")
    p.wait_for_function("document.querySelector('#pos')?.textContent.startsWith('4/4')")
    assert p.locator("#pj-in").count() == 0
    p.keyboard.press("b")
    assert (
        p.evaluate("getComputedStyle(document.querySelector('.pscreen')).backgroundColor")
        == "rgb(0, 0, 0)"
    )
    p.keyboard.press("w")
    assert (
        p.evaluate("getComputedStyle(document.querySelector('.pscreen')).backgroundColor")
        == "rgb(255, 255, 255)"
    )
    p.keyboard.press("w")
    assert p.locator(".pscreen").count() == 0
    p.keyboard.press("b")
    p.mouse.click(300, 300)
    assert p.locator(".pscreen").count() == 0
    p.keyboard.press("?")
    p.wait_for_selector(".phelp")
    assert "jump to that slide" in p.inner_text(".phelp")
    p.keyboard.press("Escape")
    assert p.locator(".phelp").count() == 0 and p.evaluate(PRES)


def test_transition_none_and_loop_wraps(open_deck):
    p = start(open_deck, "---\nloop: 1\n---\n" + DECK)
    p.wait_for_function(
        "document.querySelector('#pos').textContent.startsWith('3/4')", timeout=4000
    )  # slide 2 is hidden: the loop skips it
    p.wait_for_function(
        "document.querySelector('#pos').textContent.startsWith('1/4')", timeout=6000
    )  # and wraps after the last slide


def test_rehearse_saves_times_as_one_undo_step(open_deck, rig):
    p = start(open_deck)
    p.keyboard.press("m")
    p.click("[data-act=rehearse]")
    assert p.inner_text("[data-act=rehearse]") == "Stop rehearsing"
    go(p, "ArrowRight", "3/4")
    p.click("[data-act=end]")
    p.wait_for_selector(".psave")
    assert "Rehearsal" in p.inner_text(".psave")
    p.click(".psave >> text=Save timings")
    p.wait_for_function(
        "document.querySelector('#dirty') && !document.querySelector('#dirty')?.hidden"
    )
    p.keyboard.press("ControlOrMeta+s")
    until(lambda: rig.saved and "time: " in rig.saved[-1]["text"])
    assert rig.saved[-1]["text"].count("time: ") == 2  # slide 1 (new) and slide 3 (replaced)


def test_run_without_kernel_is_silent_on_stage_and_offline_is_marked(open_deck, rig):
    p = open_deck(
        DECK,
        viewport={"width": 1600, "height": 900},
        outputs={
            "a": [
                {
                    "ev": "output",
                    "cell": "a",
                    "type": "stream",
                    "content": {"name": "stdout", "text": "cached\n"},
                }
            ]
        },
    )
    p.keyboard.press("F5")
    p.wait_for_function(PRES)
    p.keyboard.press("v")
    p.wait_for_selector(".pv-in", state="visible")
    assert p.locator(".cell .runb, .cell .run").count() >= 1
    p.click(".cell .runb, .cell .run")
    roundtrip(p)  # a run would have been sent before this
    assert (
        p.is_hidden("#sheet")
        and "cached" in p.inner_text(".cell .out")
        and not [o for o in p.ops() if o["op"] == "execute"]
    )
    assert "offline" in p.inner_text(".pv-kernel") and p.evaluate(
        "!document.querySelector('#toast').classList.contains('on')"
    )
    p.keyboard.press("Escape")
    p.wait_for_function(f"!({PRES})")  # Edit mode: unchanged, the sheet opens
    p.click(".cell .runb, .cell .run")
    p.wait_for_selector("#sheet", state="visible")


def test_kernel_connection_is_retried_in_the_background(open_deck, rig):
    p = open_deck(DECK, viewport={"width": 1600, "height": 900})
    connect(p)
    p.keyboard.press("F5")
    p.wait_for_function(PRES)
    n = len([o for o in p.ops() if o["op"] == "connect"])
    p.host_event(
        {"ev": "state", "conn": "disconnected", "kernel": "none", "target": None, "detail": ""}
    )
    until(lambda: len([o for o in p.ops() if o["op"] == "connect"]) == n + 1, timeout=6)


def test_presenter_window_marks_offline(open_deck):
    p = open_deck(DECK, viewport={"width": 1600, "height": 900})
    pp = open_presenter(p)
    pp.wait_for_function("document.querySelector('#pv-state')?.textContent.includes('offline')")
