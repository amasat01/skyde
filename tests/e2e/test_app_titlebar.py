"""The app window's overlay title bar, page side: room for the traffic lights, drag and zoom.

The window's own title bar cannot be driven here; a test plays the window by setting what its
injected script sets and by routing the host's `/api/app/window`.
"""

import json

import pytest
from helpers import EDITOR_DECK, VIEW, prefer, ready

LIGHTS_RIGHT, LIGHTS_Y = 72, 26  # what the window states: the lights' right edge, the row's centre
MARK = (
    "window.skydeAppWindow = true; "
    f"window.skydeTitleBar = {{ lightsRight: {LIGHTS_RIGHT}, lightsCentreY: {LIGHTS_Y} }};"
)
ROW_GAP = "(() => { const r = (id) => document.getElementById(id).getBoundingClientRect();"
EMPTY_ROW_POINT = (
    ROW_GAP
    + " const mid = (r('left').right + r('pill').left) / 2;"
    + " return { x: mid, y: r('save-btn').top + r('save-btn').height / 2 }; })()"
)  # between the file name and the connection pill: nothing there


def box(page, selector):
    """The bounding box of `selector`."""
    return page.locator(selector).bounding_box()


def open_window(open_deck, theme="glass", mode="light", title_bar=True, **kw):
    """(page, asked): the editor in the app window's mark; `asked` lists the window actions sent."""
    asked = []

    def window_route(route):
        asked.append(json.loads(route.request.post_data)["action"])
        route.fulfill(status=204)

    def before(pg):
        if title_bar:
            pg.add_init_script(MARK)
        pg.add_init_script("window.skydeAppWindow = true;")
        pg.route("**/api/app/window*", window_route)
        pg.route("**/api/app/menu*", lambda route: route.fulfill(status=204))
        prefer(theme, mode)(pg)

    page = ready(open_deck(EDITOR_DECK, before=before, **VIEW, **kw))
    page.wait_for_selector("#save-btn")
    return page, asked


def press(page, point):
    """Press and release the left mouse button at `point`, and wait for the request it sends."""
    with page.expect_request("**/api/app/window*"):
        page.mouse.move(point["x"], point["y"])
        page.mouse.down()
        page.mouse.up()


def requests_before_a_probe(page, asked):
    """What was asked before a probe press on the empty row (which is itself a drag).

    Requests arrive in the order they were sent, so the probe's arrival means that every earlier
    press has either been answered or sent nothing.
    """
    press(page, page.evaluate(EMPTY_ROW_POINT))
    assert asked[-1] == "drag"
    return asked[:-1]


@pytest.mark.parametrize("theme", ["glass", "expressive"])
def test_the_top_card_runs_to_the_window_edge_and_the_row_clears_the_lights(open_deck, theme):
    page, _ = open_window(open_deck, theme)
    top = box(page, "#top")
    assert (top["x"], top["y"], top["width"]) == (0, 0, 1600)
    save = box(page, "#save-btn")
    assert save["x"] >= LIGHTS_RIGHT
    assert save["y"] + save["height"] / 2 == pytest.approx(LIGHTS_Y, abs=0.5)


def test_full_screen_gives_back_the_room_of_the_lights(open_deck):
    page, _ = open_window(open_deck)

    def announce(fullscreen):
        page.evaluate(
            "d => document.dispatchEvent(new CustomEvent('skyde-app-window', { detail: d }))",
            {"fullscreen": fullscreen},
        )

    announce(True)
    assert box(page, "#save-btn")["x"] < LIGHTS_RIGHT
    announce(False)
    assert box(page, "#save-btn")["x"] >= LIGHTS_RIGHT


def test_a_press_on_the_empty_row_asks_the_window_to_drag(open_deck):
    page, asked = open_window(open_deck)
    press(page, page.evaluate(EMPTY_ROW_POINT))
    assert asked == ["drag"]


def test_a_double_click_on_the_empty_row_asks_for_the_double_click_not_a_second_drag(open_deck):
    page, asked = open_window(open_deck)
    point = page.evaluate(EMPTY_ROW_POINT)
    page.mouse.dblclick(point["x"], point["y"])
    assert requests_before_a_probe(page, asked) == ["drag", "double-click"]


@pytest.mark.parametrize("selector", ["#save-btn", "#present", "#file", "#autosave", "#pill"])
def test_a_press_or_double_click_on_a_control_of_the_row_is_the_controls_alone(open_deck, selector):
    page, asked = open_window(open_deck)
    # synthetic events: a real click would run the control (start the show, open the sheet)
    page.evaluate(
        """(selector) => {
          const el = document.querySelector(selector), r = el.getBoundingClientRect();
          const at = { bubbles: true, button: 0 };
          at.clientX = r.x + r.width / 2;
          at.clientY = r.y + r.height / 2;
          el.dispatchEvent(new MouseEvent("mousedown", { ...at, detail: 1 }));
          el.dispatchEvent(new MouseEvent("dblclick", { ...at, detail: 2 }));
        }""",
        selector,
    )
    assert requests_before_a_probe(page, asked) == []


def test_a_press_with_a_modifier_or_the_other_button_or_below_the_row_is_not_a_drag(open_deck):
    page, asked = open_window(open_deck)
    point = page.evaluate(EMPTY_ROW_POINT)
    page.mouse.move(point["x"], point["y"])
    page.keyboard.down("Shift")
    page.mouse.down()
    page.mouse.up()
    page.keyboard.up("Shift")
    page.mouse.down(button="right")
    page.mouse.up(button="right")
    below = box(page, "#rtabs")
    page.mouse.move(below["x"] + below["width"] / 2, below["y"] + below["height"] / 2)
    page.mouse.down()
    page.mouse.up()
    assert requests_before_a_probe(page, asked) == []


def test_a_browser_tab_keeps_its_card_and_asks_nothing(open_deck):
    asked = []
    p = ready(
        open_deck(
            EDITOR_DECK,
            before=lambda pg: (
                prefer("glass", "light")(pg),
                pg.on("request", lambda r: asked.append(r.url)),
            ),
            **VIEW,
        )
    )
    assert p.evaluate("document.documentElement.classList.contains('app-title')") is False
    top = box(p, "#top")
    assert top["x"] > 0 and top["y"] > 0
    point = p.evaluate(EMPTY_ROW_POINT)
    p.mouse.dblclick(point["x"], point["y"])
    assert not [url for url in asked if "/api/app/window" in url]
