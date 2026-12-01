"""The app window's menu bar, page side: no File tab, the page list reported, the window's events.

The window's own menu and panels cannot be driven here; a test plays the window by routing the
host's `/api/app/menu` and by dispatching the DOM event the window evaluates in the page.
"""

import json

import pytest
from helpers import EDITOR_DECK, VIEW, ready

MARK = "window.skydeAppWindow = true;"  # what the window's injected script sets
PAGE_NAMES = ["workspace", "save-version", "versions", "settings"]  # the pages of the page itself
HIDDEN_AT_START = {"save-version", "versions"}  # until a workspace is open


def tell(page, detail):
    """Dispatch the event the window evaluates in the page for a menu choice."""
    page.evaluate(
        "d => document.dispatchEvent(new CustomEvent('skyde-app-menu', { detail: d }))", detail
    )


def report_where(page, reports, holds):
    """The first page list reported so far for which `holds(pages)` is true, waiting up to 5 s.

    The page reports from a mutation observer, so the host's side is polled while the page runs.
    """
    for _ in range(100):
        for report in reports:
            if holds(report["pages"]):
                return report["pages"]
        page.wait_for_timeout(50)
    raise AssertionError(f"no reported page list matched; the last was {reports[-1:]}")


def named(pages, name):
    """The entry of page `name` in a reported list."""
    return next(p for p in pages if p["name"] == name)


@pytest.fixture
def window(open_deck):
    """(page, reports): the editor as the app window shows it, and the page lists it reported."""
    reports = []

    def menu_route(route):
        reports.append(json.loads(route.request.post_data))
        route.fulfill(status=204)

    def before(pg):
        pg.add_init_script(MARK)
        pg.route("**/api/app/menu*", menu_route)

    p = ready(open_deck(EDITOR_DECK, before=before, **VIEW))
    p.wait_for_function("window.skydeAppWindow === true")
    return p, reports


def test_the_app_window_shows_no_file_tab(window):
    page, _ = window
    assert page.locator("#tab-file").is_hidden()


def test_a_browser_tab_keeps_the_file_tab_and_reports_nothing(open_deck):
    asked = []
    p = ready(
        open_deck(
            EDITOR_DECK,
            before=lambda pg: pg.on("request", lambda r: asked.append(r.url)),
            **VIEW,
        )
    )
    assert p.locator("#tab-file").is_visible()
    p.click("#tab-file")
    p.wait_for_selector("#backstage", state="visible")
    assert not [url for url in asked if "/api/app/menu" in url]


def test_the_page_reports_its_backstage_pages_plugins_included_in_order(window):
    page, reports = window
    pages = report_where(page, reports, lambda pages: "slides.share" in [p["name"] for p in pages])
    names = [p["name"] for p in pages]
    assert names == page.evaluate(
        "[...document.querySelectorAll('#bs-nav [role=tab]')].map((e) => e.dataset.page)"
    )
    assert {*PAGE_NAMES, "slides.new", "slides.open", "slides.export", "slides.share"} <= {*names}
    assert {p["name"] for p in pages if not p["enabled"]} == HIDDEN_AT_START
    assert all(p["label"] for p in pages)


def test_showing_an_entry_and_adding_a_page_are_reported_again(window):
    page, reports = window
    report_where(page, reports, lambda pages: "slides.share" in [p["name"] for p in pages])
    page.evaluate("document.querySelector('#bs-nav [data-page=\"versions\"]').hidden = false")
    pages = report_where(page, reports, lambda pages: named(pages, "versions")["enabled"])
    assert not named(pages, "save-version")["enabled"]
    page.evaluate(
        "import('/backstage.js').then((m) =>"
        " m.addPage({ name: 'echo.page', label: 'Echo', plugin: 'echo' }))"
    )
    pages = report_where(page, reports, lambda pages: "echo.page" in [p["name"] for p in pages])
    assert pages[-1] == {"name": "echo.page", "label": "Echo", "enabled": True}


def test_the_open_page_event_opens_that_backstage_page(window):
    page, _ = window
    tell(page, {"action": "page", "name": "slides.export"})
    page.wait_for_selector("#backstage", state="visible")
    assert page.get_attribute('#bs-nav [data-page="slides.export"]', "aria-selected") == "true"


def test_the_open_page_event_for_a_hidden_or_unknown_page_does_nothing(window):
    page, _ = window
    for name in ("versions", "nothing.here"):
        tell(page, {"action": "page", "name": name})
    assert page.locator("#backstage").is_hidden()
    assert page.errors == []


def test_escape_returns_focus_to_where_it_was_not_to_the_hidden_tab(window):
    page, _ = window
    page.focus("#save-btn")
    tell(page, {"action": "page", "name": "settings"})
    page.wait_for_selector("#backstage", state="visible")
    page.keyboard.press("Escape")
    page.wait_for_selector("#backstage", state="hidden")
    assert page.evaluate("document.activeElement.id") == "save-btn"


@pytest.mark.parametrize(
    ("detail", "route", "sent"),
    [
        ({"action": "open", "path": "/w/a"}, "**/api/workspace/open*", {"path": "/w/a"}),
        ({"action": "new", "path": "/w/b"}, "**/api/workspace?*", {"path": "/w/b"}),
        (
            {"action": "bundle", "bundle": "/w/c.skydebundle", "path": "/w/c"},
            "**/api/workspace/from-bundle*",
            {"bundle": "/w/c.skydebundle", "path": "/w/c"},
        ),
    ],
)
def test_a_chosen_folder_or_bundle_goes_where_the_workspace_page_sends_it(
    window, detail, route, sent
):
    page, _ = window
    bodies = []

    def refuse(r):
        bodies.append(json.loads(r.request.post_data))
        r.fulfill(status=400, body="refused in the test")

    page.route(route, refuse)
    tell(page, detail)
    page.wait_for_function("document.getElementById('toast')?.textContent.includes('refused')")
    assert bodies == [sent]
