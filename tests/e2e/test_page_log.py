"""The page's problems sent to the app's log: errors, uncaught rejections, stalls.

The log file itself is written by the app crate (its own tests); a test plays the window by routing
the host's `/api/app/log`.
"""

import json

import pytest
from helpers import EDITOR_DECK, VIEW, ready

MARK = "window.skydeAppWindow = true;"  # what the window's injected script sets


def entries_where(page, entries, holds):
    """The entries sent so far, once one of them satisfies `holds`, waiting up to 5 s."""
    for _ in range(100):
        if any(holds(e) for e in entries):
            return entries
        page.wait_for_timeout(50)
    raise AssertionError(f"no entry matched; sent were {entries}")


@pytest.fixture
def window(open_deck):
    """(page, entries): the editor as the app window shows it, and the entries it sent."""
    entries = []

    def log_route(route):
        entries.append(json.loads(route.request.post_data))
        route.fulfill(status=204)

    def before(pg):
        pg.add_init_script(MARK)
        pg.route("**/api/app/log*", log_route)

    return ready(open_deck(EDITOR_DECK, before=before, **VIEW)), entries


def test_an_error_thrown_in_the_page_is_sent_with_where_it_was_thrown(window):
    page, entries = window
    page.evaluate("setTimeout(() => { throw new Error('boom in a timer'); })")
    sent = entries_where(page, entries, lambda e: "boom in a timer" in e["message"])
    error = next(e for e in sent if "boom in a timer" in e["message"])
    assert error["kind"] == "error" and "deck-root" in error["detail"]


def test_a_rejection_nobody_caught_is_sent(window):
    page, entries = window
    page.evaluate("Promise.reject(new Error('nobody waits for me')); null")
    sent = entries_where(page, entries, lambda e: e["message"] == "nobody waits for me")
    assert any(e["kind"] == "rejection" for e in sent)


def test_a_main_thread_that_did_not_run_for_seconds_is_sent_as_a_stall(window):
    page, entries = window
    busy = "() => { const end = performance.now() + 3200; while (performance.now() < end); }"
    page.evaluate(busy)  # the main thread is held for 3.2 s, past the 2.5 s a stall needs
    sent = entries_where(page, entries, lambda e: e["kind"] == "stall")
    stall = next(e for e in sent if e["kind"] == "stall")
    assert stall["message"].startswith("the page did not run for ")


def test_the_same_error_again_is_sent_once(window):
    page, entries = window
    page.evaluate("for (let i = 0; i < 5; i++) setTimeout(() => { throw new Error('again'); })")
    entries_where(page, entries, lambda e: "again" in e["message"])
    page.wait_for_timeout(300)
    assert sum("again" in e["message"] for e in entries) == 1


def test_a_browser_tab_sends_nothing(open_deck):
    asked = []
    p = ready(
        open_deck(
            EDITOR_DECK,
            before=lambda pg: pg.on("request", lambda r: asked.append(r.url)),
            **VIEW,
        )
    )
    p.evaluate("setTimeout(() => { throw new Error('only the console hears this'); })")
    p.wait_for_timeout(300)
    assert not [url for url in asked if "/api/app/log" in url]
