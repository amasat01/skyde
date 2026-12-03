"""Opening through Finder, page side: the menu's Open… events and the Workspace page's buttons.

The window's Finder panel cannot be driven here; a test plays the window by routing the host's
`/api/app/pick` and by dispatching the DOM event the window evaluates in the page.
"""

import json
import os

import pytest
from helpers import EDITOR_DECK, VIEW, ready, until

MARK = "window.skydeAppWindow = true;"  # what the window's injected script sets
TOAST_REFUSED = "document.getElementById('toast')?.textContent.includes('refused')"


def tell(page, detail):
    """Dispatch the event the window evaluates in the page for a menu choice."""
    page.evaluate(
        "d => document.dispatchEvent(new CustomEvent('skyde-app-menu', { detail: d }))", detail
    )


def refuse(page, route):
    """Answer the requests to `route` with a 400, and return the list of bodies they sent."""
    bodies = []

    def handler(r):
        bodies.append(json.loads(r.request.post_data))
        r.fulfill(status=400, body="refused in the test")

    page.route(route, handler)
    return bodies


def app_page(open_deck, picked):
    """The editor as the app window shows it; Finder answers `picked`."""
    asked = []

    def pick_route(route):
        asked.append(json.loads(route.request.post_data))
        if picked is None:
            route.fulfill(status=204)
        else:
            route.fulfill(json={"path": picked})

    def before(pg):
        pg.add_init_script(MARK)
        pg.route("**/api/app/menu*", lambda r: r.fulfill(status=204))
        pg.route("**/api/app/pick*", pick_route)

    page = ready(open_deck(EDITOR_DECK, before=before, **VIEW))
    page.wait_for_function("window.skydeAppWindow === true")
    return page, asked


@pytest.mark.parametrize(
    ("detail", "route", "sent"),
    [
        (
            {"action": "deck", "path": "/w/a.md"},
            "**/api/open?*",
            {"path": "/w/a.md", "as": "slides.deck"},
        ),
        ({"action": "folder", "path": "/w/f"}, "**/api/open/folder*", {"path": "/w/f"}),
    ],
)
def test_a_deck_or_folder_chosen_in_open_goes_to_the_host_route_that_opens_it(
    open_deck, detail, route, sent
):
    page, _ = app_page(open_deck, None)
    bodies = refuse(page, route)
    tell(page, detail)
    page.wait_for_function(TOAST_REFUSED)
    assert bodies == [sent]


def test_a_deck_chosen_in_open_opens_on_the_host(open_deck, rig):
    """The real route, not a refusal: a Markdown file opens as a deck only when named as one."""
    page, _ = app_page(open_deck, None)
    other = os.path.join(rig.dir.name, "other.md")
    with open(other, "w", encoding="utf-8") as f:
        f.write("# Other deck\n")
    tell(page, {"action": "deck", "path": other})
    page.wait_for_function(
        "document.querySelector('.deck-root')?.textContent.includes('Other deck')"
    )


@pytest.mark.parametrize(
    ("button", "route", "sent", "asks"),
    [
        (
            "ws-open",
            "**/api/workspace/open*",
            {"path": "/picked"},
            [{"kind": "folder", "title": "Open a workspace folder"}],
        ),
        (
            "ws-new",
            "**/api/workspace?*",
            {"path": "/picked"},
            [{"kind": "folder", "title": "Choose the folder of the new workspace"}],
        ),
        (
            "bundle-open",
            "**/api/workspace/from-bundle*",
            {"bundle": "/picked", "path": "/picked"},
            [
                {
                    "kind": "file",
                    "title": "Choose a workspace bundle",
                    "extensions": ["skydebundle"],
                },
                {"kind": "folder", "title": "Choose the folder to open the bundle into"},
            ],
        ),
    ],
)
def test_an_empty_path_field_asks_finder_in_the_app_window(open_deck, button, route, sent, asks):
    page, asked = app_page(open_deck, "/picked")
    bodies = refuse(page, route)
    page.evaluate("document.getElementById('ws-path').value = ''")
    page.evaluate(f"document.getElementById('{button}').click()")
    page.wait_for_function(TOAST_REFUSED)
    assert bodies == [sent]
    assert asked == asks


def test_a_cancelled_panel_opens_nothing(open_deck):
    page, asked = app_page(open_deck, None)
    bodies = refuse(page, "**/api/workspace/open*")
    page.evaluate("document.getElementById('ws-open').click()")
    page.wait_for_timeout(300)
    assert len(asked) == 1 and bodies == []


def test_a_typed_path_does_not_ask_finder(open_deck):
    page, asked = app_page(open_deck, "/picked")
    bodies = refuse(page, "**/api/workspace/open*")
    page.evaluate("document.getElementById('ws-path').value = '/typed'")
    page.evaluate("document.getElementById('ws-open').click()")
    page.wait_for_function(TOAST_REFUSED)
    assert bodies == [{"path": "/typed"}] and asked == []


def test_a_browser_tab_never_asks_finder(open_deck):
    asked = []
    page = ready(
        open_deck(
            EDITOR_DECK,
            before=lambda pg: pg.on("request", lambda r: asked.append(r.url)),
            **VIEW,
        )
    )
    page.evaluate("document.getElementById('ws-open').click()")
    page.wait_for_function("document.getElementById('toast')?.textContent.includes('Type')")
    assert not [url for url in asked if "/api/app/pick" in url]


def test_the_app_window_goes_full_screen_through_the_host_not_the_page(open_deck):
    page, _ = app_page(open_deck, None)
    sent = []
    page.route(
        "**/api/app/window*",
        lambda r: (sent.append(json.loads(r.request.post_data)), r.fulfill(status=204)),
    )
    page.evaluate("import('/views.js').then((m) => m.fullscreen(true))")
    page.wait_for_function("document.body.classList.contains('view-fullscreen')")
    page.evaluate("import('/views.js').then((m) => m.fullscreen(false))")
    page.wait_for_function("!document.body.classList.contains('view-fullscreen')")
    page.wait_for_timeout(200)
    assert sent == [
        {"action": "fullscreen", "on": True},
        {"action": "fullscreen", "on": False},
    ]
    assert page.evaluate("document.fullscreenElement === null")


def test_a_show_in_the_app_window_leaves_full_screen_to_the_window_and_ends_when_it_leaves(
    open_deck,
):
    page, _ = app_page(open_deck, None)
    sent = []
    page.route(
        "**/api/app/window*",
        lambda r: (sent.append(json.loads(r.request.post_data)), r.fulfill(status=204)),
    )
    page.evaluate(
        "window.__asked = 0; document.documentElement.requestFullscreen = async () => "
        "{ window.__asked++; }; null"  # a function as the last value would be called by evaluate
    )
    page.click("#present")
    page.wait_for_selector(".deck-root.presenting")
    until(lambda: {"action": "fullscreen", "on": True} in sent)

    def window_says(on):
        page.evaluate(
            "on => document.dispatchEvent(new CustomEvent('skyde-app-window', "
            "{ detail: { fullscreen: on } }))",
            on,
        )

    window_says(True)  # the window reached full screen: the show goes on
    page.wait_for_timeout(100)
    assert page.locator(".deck-root.presenting").count() == 1
    window_says(False)  # the user took the window out of full screen: the show ends
    page.wait_for_selector(".deck-root:not(.presenting)")
    assert page.evaluate("window.__asked") == 0  # the page never asked for its own full screen


def test_a_browser_tab_keeps_its_page_full_screen(open_deck):
    asked = []
    page = ready(
        open_deck(
            EDITOR_DECK,
            before=lambda pg: pg.on("request", lambda r: asked.append(r.url)),
            **VIEW,
        )
    )
    page.evaluate("import('/views.js').then((m) => m.fullscreen(true))")
    page.wait_for_function("document.body.classList.contains('view-fullscreen')")
    assert not [url for url in asked if "/api/app/window" in url]
