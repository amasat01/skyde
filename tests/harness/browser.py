"""The Playwright browser of the suite: Chrome by default, WebKit with `SKYDE_BROWSER=webkit`.

The pages run under the host's real content security policy: every violation a page reports is
recorded, and `wait_for_function` polls through `evaluate` because Playwright's own builds its
predicate with eval(), which that policy refuses.
"""

import os
import time

from playwright.sync_api import TimeoutError as PlaywrightTimeout


def launch(playwright):
    """Launch the browser `SKYDE_BROWSER` names (chrome or webkit; default chrome), headless."""
    if os.environ.get("SKYDE_BROWSER", "chrome") == "webkit":
        browser = playwright.webkit.launch(headless=True)
    else:
        browser = playwright.chromium.launch(channel="chrome", headless=True)
    watch_csp(browser)
    return browser


def poll_instead_of_eval(page):
    """Make `page.wait_for_function` poll through `page.evaluate`."""

    def wait_for_function(expression, arg=None, *, timeout=None, polling=None):
        deadline = time.monotonic() + (30000 if timeout is None else timeout) / 1000
        while not (value := page.evaluate(expression, arg)):
            if time.monotonic() > deadline:
                raise PlaywrightTimeout(f"wait_for_function timed out on: {expression[:200]}")
            page.wait_for_timeout(30)
        return value

    page.wait_for_function = wait_for_function
    return page


def watch_csp(browser):
    """Record every content security policy violation any page or context of `browser` reports.

    Every page of a context is adapted when the context announces it, so a popup the page opens
    (the presenter window) polls and reports like the pages the tests create themselves.
    """
    browser.csp_violations = []

    def note(message):
        if "Content Security Policy" in message.text:
            browser.csp_violations.append(message.text)

    def adapt_context(context):
        context.on("console", note)
        context.on("page", poll_instead_of_eval)
        return context

    new_page, new_context = browser.new_page, browser.new_context

    def page_in_adapted_context(**kw):
        page = new_page(**kw)
        adapt_context(page.context)
        return poll_instead_of_eval(page)

    browser.new_page = page_in_adapted_context
    browser.new_context = lambda **kw: adapt_context(new_context(**kw))
