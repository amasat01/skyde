"""Tests of presenting: chrome and cursor hiding.

They cover the bar, keys, laser, reduced motion, presenter and cockpit views.
"""

from helpers import at, connect, open_presenter, ops, until

DECK = """# One
```{code-cell} python
:id: a
x = 1
```
```{code-cell} python
:id: b
y = 2
```

---

# Two
```{code-cell} python
:id: c
z = 3
```
```{code-cell} python
:id: d
w = 4
```
"""
PRES = "document.querySelector('.deck-root').classList.contains('presenting')"
SIZE = {
    "viewport": {"width": 1600, "height": 900}
}  # pages open at this size: a resize after load re-fits the stage later


def start(open_deck, **kw):
    p = open_deck(DECK, **SIZE, **kw)
    connect(p)  # running cells needs a kernel, as for a user
    p.evaluate("window.__skydeTest.present()")
    p.wait_for_function(PRES)
    return p


def test_enter_hides_top_and_exits_on_esc(open_deck):
    p = start(open_deck)
    assert not p.is_visible("#top")
    p.mouse.move(400, 1)
    assert not p.is_visible("#top")  # no hover reveal
    p.keyboard.press("Escape")
    p.wait_for_function(f"!({PRES})")
    assert p.is_visible("#top")
    p.evaluate("window.__skydeTest.present()")
    p.wait_for_function(PRES)
    p.wait_for_function(
        "!!document.fullscreenElement"
    )  # a real user leave follows a real fullscreen
    p.evaluate("document.exitFullscreen()")
    p.wait_for_function(f"!({PRES})")


def test_cursor_hides_when_idle(open_deck):
    p = open_deck(DECK)
    p.evaluate("window.__skydeTest.timers.idle = 150; window.__skydeTest.present()")
    p.mouse.move(300, 300)
    p.wait_for_function("document.querySelector('.deck-root').classList.contains('idle')")
    assert p.evaluate("getComputedStyle(document.querySelector('#stage')).cursor") == "none"
    p.mouse.move(310, 310)
    assert not p.evaluate("document.querySelector('.deck-root').classList.contains('idle')")


def test_bottom_bar_shows_and_fades(open_deck):
    p = start(open_deck)
    p.evaluate("window.__skydeTest.timers.bar = 200")
    assert not p.is_visible(".pbar")
    p.mouse.move(800, 400)
    assert not p.is_visible(".pbar")
    p.mouse.move(300, 870)
    p.wait_for_selector(".pbar", state="visible")
    p.mouse.move(800, 400)
    p.wait_for_selector(".pbar", state="hidden")
    p.keyboard.press("m")
    p.wait_for_selector(".pbar", state="visible")
    p.wait_for_selector(".pbar", state="hidden")


def test_the_presenting_bar_shows_the_position_and_its_buttons_act(open_deck, rig):
    p = start(open_deck)
    p.keyboard.press("m")
    p.wait_for_selector(".pbar", state="visible")
    assert p.inner_text(".ppos") == "1 / 2"
    p.click("[data-act=next]")
    p.wait_for_function("document.querySelector('#pos')?.textContent === '2/2'")
    assert p.inner_text(".ppos") == "2 / 2"
    p.click("[data-act=prev]")
    p.wait_for_function("document.querySelector('#pos')?.textContent === '1/2'")
    p.click("[data-act=run]")
    p.wait_for_function("document.querySelectorAll('.cell[data-status=ok]').length === 2")
    ex = ops(rig, "execute")
    assert [o["cell"] for o in ex] == ["slides.a", "slides.b"]
    p.click("[data-act=stop]")
    until(lambda: len(ops(rig, "interrupt")) == 1)
    p.click("[data-act=laser]")
    assert p.evaluate("document.querySelector('.deck-root').classList.contains('laser')")
    p.click("[data-act=gauges]")
    p.wait_for_selector("#overlay .gauges", state="attached")
    with p.context.expect_page() as info:
        p.click("[data-act=presenter]")
    assert "window=slides.presenter" in info.value.url
    p.click("[data-act=end]")
    p.wait_for_function(f"!({PRES})")


def items(p):
    return p.eval_on_selector_all(".pmenu button", "bs => bs.map(b => b.textContent)")


def test_the_cell_context_menu_lists_its_commands_while_presenting(open_deck, rig):
    p = start(open_deck)
    p.click(".cell .editor", button="right")
    assert items(p) == [
        "Run cell",
        "Run slide",
        "Stop",
        "Restart kernel",
        "Clear output",
        "Laser pointer",
        "Zoom",
        "Pen",
        "Highlighter",
        "Eraser",
        "Clear ink",
        "Keep ink on slide",
        "Show gauges",
        "Presenter view",
        "Presenter window",
        "Rehearse",
        "Record",
        "End show",
    ]
    p.keyboard.press("ArrowDown")
    assert p.evaluate("document.activeElement.textContent") == "Run slide"
    p.keyboard.press("ArrowUp")
    p.keyboard.press("ArrowUp")
    assert p.evaluate("document.activeElement.textContent") == "End show"
    p.keyboard.press("Escape")
    assert not p.query_selector(".pmenu") and p.evaluate(PRES)
    p.mouse.click(800, 700, button="right")  # stage, not a cell
    assert items(p) == [
        "Run slide",
        "Stop",
        "Restart kernel",
        "Laser pointer",
        "Zoom",
        "Pen",
        "Highlighter",
        "Eraser",
        "Clear ink",
        "Keep ink on slide",
        "Show gauges",
        "Presenter view",
        "Presenter window",
        "Rehearse",
        "Record",
        "End show",
    ]
    seen = len(rig.events)
    p.click(".pmenu >> text=Restart kernel")
    until(lambda: len(ops(rig, "restart")) == 1)
    until(  # the real kernel is back before a cell is run on it
        lambda: any(e["ev"] == "state" and e.get("kernel") == "idle" for e in rig.events[seen:])
    )
    p.click(".cell .editor", button="right")
    p.click(".pmenu >> text=Run cell")
    p.wait_for_function("document.querySelectorAll('.cell[data-status=ok]').length === 1")
    assert ops(rig, "execute")[-1]["cell"] == "slides.a"
    p.click(".cell .editor", button="right")
    p.click(".pmenu >> text=Clear output")
    assert p.inner_text(".cell .out") == ""


def test_the_laser_follows_the_pointer_and_leaves_on_the_key(open_deck):
    p = open_deck(DECK, **SIZE)
    pp = open_presenter(p)
    p.keyboard.press("l")
    assert p.evaluate("document.querySelector('.deck-root').classList.contains('laser')")
    r = p.evaluate(
        (
            "(() => { const r = document.querySelector('#stage').getBoundingClientRect(); return "
            "[r.left + r.width / 4, r.top + r.height / 2] })()"
        )
    )
    p.mouse.move(*r)
    d = p.locator(".laser-dot:not(.trail)")
    d.wait_for(state="visible")
    assert abs(d.bounding_box()["x"] + 7 - r[0]) < 2
    pp.wait_for_selector(".laser-dot", state="visible")
    pb = pp.evaluate(
        (
            "(() => { const r = document.querySelector('#pv-cur').getBoundingClientRect(); return "
            "[r.left, r.width, r.top, r.height] })()"
        )
    )
    box = pp.locator(".laser-dot").bounding_box()
    assert (
        abs((box["x"] + 7 - pb[0]) / pb[1] - 0.25) < 0.02
        and abs((box["y"] + 7 - pb[2]) / pb[3] - 0.5) < 0.02
    )
    p.mouse.move(2, 2)
    p.wait_for_selector(".laser-dot", state="hidden")
    p.keyboard.press("l")
    assert not p.evaluate("document.querySelector('.deck-root').classList.contains('laser')")


def test_ending_the_show_with_the_laser_on_turns_the_laser_off(open_deck):
    p = open_deck(DECK, **SIZE)
    p.evaluate("window.__skydeTest.present()")
    p.wait_for_function(PRES)
    p.keyboard.press("l")
    p.mouse.move(800, 450)
    p.wait_for_selector(".laser-dot:not(.trail)", state="visible")
    p.keyboard.press("Escape")
    p.wait_for_function(f"!({PRES})")
    assert not p.evaluate("document.querySelector('.deck-root').classList.contains('laser')")
    assert p.locator(".laser-dot:visible").count() == 0
    assert p.locator("[data-act=laser][aria-pressed=true]").count() == 0


def test_reduced_motion_turns_the_laser_trail_off(browser, rig, open_deck):
    p = open_deck(DECK, **SIZE)
    p.emulate_media(reduced_motion="reduce")
    p.evaluate("window.__skydeTest.present()")
    p.keyboard.press("l")
    p.mouse.move(500, 400)
    p.mouse.move(520, 410)
    assert (
        p.evaluate("getComputedStyle(document.querySelector('.laser-dot.trail')).display") == "none"
    )
    assert (
        p.evaluate("getComputedStyle(document.querySelector('.pbar')).transitionDuration") == "0s"
    )


def test_f_toggles_presenting_and_the_top_bar(open_deck):
    p = open_deck(DECK)
    assert p.is_visible("#top")
    p.keyboard.press("f")
    p.wait_for_function(
        (
            "document.querySelector('.deck-root').classList.contains('presenting') && "
            "document.body.classList.contains('view-fullscreen')"
        )
    )
    p.wait_for_function("document.querySelector('#top')?.getBoundingClientRect().bottom <= 0")
    p.keyboard.press("f")
    p.wait_for_function(
        (
            "!document.querySelector('.deck-root').classList.contains('presenting') && "
            "!document.body.classList.contains('view-fullscreen')"
        )
    )
    p.wait_for_function("document.querySelector('#top')?.getBoundingClientRect().bottom > 0")


NOTED = DECK.replace("\n---\n", "\n<!-- speaker note -->\n\n---\n", 1)


def test_f5_shift_f5_and_esc_keep_the_slide(open_deck):
    p = open_deck(NOTED)
    p.keyboard.press("ArrowRight")
    at(p, "2/2")
    p.keyboard.press("F5")
    p.wait_for_function(PRES)
    assert p.inner_text("#pos") == "2/2"
    p.keyboard.press("Escape")
    p.wait_for_function(f"!({PRES})")
    assert p.inner_text("#pos") == "2/2" and p.is_visible("#top")
    p.keyboard.press("Shift+F5")
    p.wait_for_function(PRES)
    at(p, "1/2")


def test_cmd_return_presents_from_here_and_cmd_shift_return_from_the_first_slide(open_deck):
    p = open_deck(NOTED)
    p.keyboard.press("ArrowRight")
    at(p, "2/2")
    p.keyboard.press("Meta+Enter")
    p.wait_for_function(PRES)
    assert p.inner_text("#pos") == "2/2"
    p.keyboard.press("Escape")
    p.wait_for_function(f"!({PRES})")
    p.keyboard.press("Meta+Shift+Enter")
    p.wait_for_function(PRES)
    at(p, "1/2")
    assert "Cmd+Return" in p.get_attribute("#present", "title")


def test_cmd_return_in_a_cell_runs_the_cell_and_does_not_present(open_deck, rig):
    p = open_deck(DECK, **SIZE)
    connect(p)
    p.click(".cell .cm-content >> nth=0")
    p.keyboard.press("Meta+Enter")
    until(lambda: ops(rig, "execute") and ops(rig, "execute")[-1]["cell"] == "slides.a")
    assert not p.evaluate(PRES)


def test_plain_presenter_and_window_views(open_deck):
    p = open_deck(NOTED, **SIZE)
    p.keyboard.press("F5")
    p.wait_for_function(PRES)
    assert not p.is_visible(".pv-in")
    p.keyboard.press("v")
    p.wait_for_selector(".pv-in", state="visible")
    p.wait_for_function("document.querySelector('.pv-notes')?.textContent === 'speaker note'")
    assert (
        p.is_visible(".slide .cell")
        and p.inner_text(".pv-in .pv-frame h1") == "Two"
        and p.inner_text(".pv-timer").count(":") == 1
    )
    # the real stage is refitted next to the cockpit by a ResizeObserver (async): wait for it rather
    # than sample once
    p.wait_for_function(
        "document.querySelector('#stage')?.getBoundingClientRect().width < 1000", timeout=3000
    )
    p.keyboard.press("m")
    p.wait_for_selector(".pbar", state="visible")
    assert p.inner_text("[data-act=view]") == "Plain view"
    p.keyboard.press("v")
    p.wait_for_selector(".pv-in", state="hidden")
    with p.context.expect_page() as info:
        p.click("[data-act=presenter]")
    assert "window=slides.presenter" in info.value.url


def test_cockpit_hosts_a_live_cell(open_deck, rig):
    p = open_deck(NOTED, **SIZE)
    connect(p)
    p.keyboard.press("F5")
    p.keyboard.press("v")
    p.wait_for_selector(".pv-in", state="visible")
    p.click(".cell .run")
    p.wait_for_selector(".cell[data-status=ok]")
    assert [o["cell"] for o in rig.ops if o["op"] == "execute"] == ["slides.a"] and p.inner_text(
        ".pv-kernel"
    ) == "idle"


def test_cockpit_shows_unsaved_text_from_deck_text(open_deck):
    p = open_deck(NOTED)
    p.evaluate("window.__skydeTest.app.deckText = () => `${window.__text}`")
    p.evaluate("window.__text = '# One\\n<!-- fresh note -->\\n\\n---\\n\\n# Changed next'")
    p.keyboard.press("F5")
    p.wait_for_function(PRES)
    p.keyboard.press("v")
    p.wait_for_function("document.querySelector('.pv-notes')?.textContent === 'fresh note'")
    assert p.inner_text(".pv-in .pv-frame h1") == "Changed next"


def wait_show_and_fullscreen_ended(p):
    """Wait until the show has ended and the page has left fullscreen.

    A timeout names which of the two still holds.
    """
    try:
        p.wait_for_function(f"!({PRES}) && !document.fullscreenElement")
    except Exception as timeout:
        presenting, fullscreen = p.evaluate(f"[{PRES}, !!document.fullscreenElement]")
        raise AssertionError(f"presenting={presenting} fullscreen={fullscreen}") from timeout


def test_enter_then_immediate_escape_never_sticks_in_fullscreen(open_deck):
    p = open_deck(NOTED)
    for _ in range(10):
        p.evaluate("window.__skydeTest.present()")
        p.keyboard.press("Escape")
    wait_show_and_fullscreen_ended(p)
    p.evaluate("window.__skydeTest.present()")
    p.wait_for_function(PRES)  # and it still enters afterwards
    p.keyboard.press("Escape")
    wait_show_and_fullscreen_ended(p)


def test_an_escape_the_browser_takes_before_fullscreen_is_reached_ends_the_show(open_deck):
    # WebKit can take the Escape keydown while the switch into fullscreen is still in flight: the
    # page sees only the keyup, then a fullscreen exit, before this show ever reached fullscreen.
    # The request is held unanswered and the events are sent in that order, so the order is forced.
    p = open_deck(NOTED)
    p.evaluate(
        """() => {
          window.fullscreenAsks = 0;
          document.documentElement.requestFullscreen = () => {
            window.fullscreenAsks += 1;
            return new Promise(() => {});
          };
        }"""
    )
    p.evaluate("window.__skydeTest.present()")
    p.wait_for_function(PRES)
    p.evaluate(
        """() => {
          document.dispatchEvent(new KeyboardEvent("keyup", { key: "Escape", bubbles: true }));
          document.dispatchEvent(new Event("fullscreenchange"));
        }"""
    )
    assert p.evaluate(f"[{PRES}, window.fullscreenAsks]") == [False, 1]


def test_the_audience_does_not_see_the_line_a_cell_was_last_left_on(open_deck):
    p = open_deck(DECK)
    active = "getComputedStyle(document.querySelector('.cell .cm-activeLine')).backgroundColor"
    assert p.evaluate(active) != "rgba(0, 0, 0, 0)"  # the editor marks it while editing
    p.evaluate("window.__skydeTest.present()")
    p.wait_for_function(PRES)
    assert p.evaluate(active) == "rgba(0, 0, 0, 0)"


def trail_distance(p, x, y):
    """How far the laser trail's centre is from (x, y)."""
    box = p.locator(".laser-dot.trail").bounding_box()
    return ((box["x"] + 7 - x) ** 2 + (box["y"] + 7 - y) ** 2) ** 0.5


def test_the_laser_trail_follows_the_pointer_a_short_time_behind(open_deck):
    p = open_deck(DECK, **SIZE)
    p.evaluate("window.__skydeTest.present()")
    p.wait_for_function(PRES)
    p.keyboard.press("l")
    speed, step_ms = 0.6, 16  # pointer pixels per millisecond, and the pause between moves
    x, y = 400, 450
    p.mouse.move(x, y)
    worst = 0
    for _ in range(40):
        x += speed * step_ms
        p.mouse.move(x, y)
        p.wait_for_timeout(step_ms)
        worst = max(worst, trail_distance(p, x, y))
    # the pointer covered speed * 150 ms in the window the trail may lag by (plus a frame of slack)
    assert worst < speed * 150 + 40
    p.wait_for_timeout(250)
    assert trail_distance(p, x, y) < 2
