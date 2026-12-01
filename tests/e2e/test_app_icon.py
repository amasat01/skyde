"""The app's Dock icon, page side: the accent in force reported to the host, and again on a change.

The Dock itself cannot be seen here; a test plays the window by routing the host's
`/api/app/icon` (the drawing is pinned by the app crate's own tests).
"""

import json

import pytest
from helpers import EDITOR_DECK, VIEW, ready

MARK = "window.skydeAppWindow = true;"  # what the window's injected script sets
GLASS_BLUE = "#0066d6"  # the chrome's own accent (chrome.css), with the Mac's accent unknown
PURPLE = "#5b1f8a"  # dark enough that Glass keeps it as the fill under white text


def accents_until(page, reports, accent):
    """The accents reported, once `accent` is among them, waiting up to 5 s."""
    for _ in range(100):
        seen = [r["accent"] for r in reports]
        if accent in seen:
            return seen
        page.wait_for_timeout(50)
    raise AssertionError(f"{accent} was not reported; the reports were {reports}")


def set_field(page, field, value, event):
    """Set the Settings page's `field` to `value` as the user would, firing `event`."""
    page.evaluate(
        """([id, v, ev]) => { const f = document.getElementById(id);
                            f.value = v; f.dispatchEvent(new Event(ev)); }""",
        [field, value, event],
    )


def choose_colour(page, hex_colour):
    """Pick `hex_colour` as the Glass accent, as the Settings page's colour field does."""
    set_field(page, "ap-glass-colour", hex_colour, "input")


@pytest.fixture
def window(open_deck):
    """(page, reports): the editor as the app window shows it, and the accents it reported."""
    reports = []

    def icon_route(route):
        reports.append(json.loads(route.request.post_data))
        route.fulfill(status=204)

    def before(pg):
        pg.add_init_script(MARK)
        pg.route("**/api/app/icon*", icon_route)

    p = ready(open_deck(EDITOR_DECK, before=before, color_scheme="light", **VIEW))
    return p, reports


def test_the_app_window_reports_the_chromes_accent_at_start(window):
    page, reports = window
    assert accents_until(page, reports, GLASS_BLUE) == [GLASS_BLUE]


def test_a_new_accent_is_reported_once(window):
    page, reports = window
    accents_until(page, reports, GLASS_BLUE)
    choose_colour(page, PURPLE)
    choose_colour(page, PURPLE)  # the same accent again: nothing new to tell
    page.evaluate("document.dispatchEvent(new Event('skyde-appearance'))")
    assert accents_until(page, reports, PURPLE) == [GLASS_BLUE, PURPLE]


def test_an_accent_given_as_a_light_dark_pair_is_reported_as_the_colour_shown(window):
    page, reports = window
    accents_until(page, reports, GLASS_BLUE)
    set_field(page, "ap-theme", "expressive", "change")  # its tokens are light-dark() pairs
    shown = page.evaluate(
        """() => { const s = document.createElement('span');
                   s.style.color = 'var(--chrome-accent)'; document.body.append(s);
                   const c = getComputedStyle(s).color; s.remove(); return c; }"""
    )
    rgb = [int(x) for x in shown[shown.index("(") + 1 : -1].split(",")]
    expected = "#" + "".join(f"{c:02x}" for c in rgb)
    assert accents_until(page, reports, expected)[-1] == expected != GLASS_BLUE


def test_a_refused_accent_is_shown_and_sent_again_on_the_next_change(open_deck):
    tried = []

    def refuse(route):
        tried.append(json.loads(route.request.post_data)["accent"])
        route.fulfill(status=503, body="the app is not running yet")

    def before(pg):
        pg.add_init_script(MARK)
        pg.route("**/api/app/icon*", refuse)

    page = ready(open_deck(EDITOR_DECK, before=before, color_scheme="light", **VIEW))
    page.wait_for_function(
        "document.querySelector('#toast')?.textContent.includes('the app is not running yet')"
    )
    before_change = len(tried)
    page.evaluate("document.dispatchEvent(new Event('skyde-appearance'))")
    for _ in range(100):
        if len(tried) > before_change:
            break
        page.wait_for_timeout(50)
    assert len(tried) > before_change and set(tried) == {GLASS_BLUE}


def test_a_browser_tab_reports_no_accent(open_deck):
    asked = []
    p = ready(
        open_deck(
            EDITOR_DECK,
            before=lambda pg: pg.on("request", lambda r: asked.append(r.url)),
            **VIEW,
        )
    )
    choose_colour(p, PURPLE)
    p.wait_for_timeout(300)  # the change has had its time to be reported, were it ever
    assert not [url for url in asked if "/api/app/icon" in url]
