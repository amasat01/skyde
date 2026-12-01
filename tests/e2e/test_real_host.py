"""End to end: the host (Local transport, the interpreter's own ipykernel in tmux) + a real page."""

import json
import os
import sys

from helpers import open_rig_page, sheet, tab
from playwright.sync_api import TimeoutError as PlaywrightTimeout

SESSION = f"e2ereal{os.getpid()}"


def run(page, code):
    page.click(".cell:last-of-type .cm-content")
    page.keyboard.press("ControlOrMeta+a")
    page.keyboard.type(code)
    page.keyboard.press("Control+Enter")


def test_real_host_local_kernel(browser, rig):
    page = browser.new_page()
    # every host event the page received, so a failed wait can tell which side lost the message
    events = []
    page.on(
        "websocket",
        lambda ws: ws.on("framereceived", lambda f: events.append(json.loads(f).get("ev"))),
    )
    try:
        errors = []
        page.on("pageerror", lambda e: errors.append(str(e)))
        page.on("dialog", lambda d: d.accept())
        open_rig_page(page, rig)
        sheet(page)
        page.fill("#python", sys.executable)
        sheet(page)
        page.fill("#session", SESSION)
        sheet(page)
        page.click("#connect")
        page.wait_for_selector("#status:has-text('idle')", timeout=30000)
        run(page, "x = 41\nprint('hi')\nx + 1")
        try:
            page.wait_for_selector(".cell[data-status='ok']", timeout=15000)
        except PlaywrightTimeout:
            # no `output`: iopub lost; `output` but no `done`: the host lacks the shell reply or
            # the idle; `done` but no ok: the page did not apply it
            status, cell = (
                page.inner_text("#status"),
                page.get_attribute(".cell:last-of-type", "data-status"),
            )
            raise AssertionError(
                (
                    f"cell never ok: status={status!r} cell={cell!r} events after "
                    f"connect={events[-30:]}"
                )
            )
        assert "hi" in page.inner_text(".cell .out") and "42" in page.inner_text(".cell .out")
        run(
            page,
            "from IPython.display import SVG, display\n"
            'display(SVG(\'<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"/>\'))',
        )
        page.wait_for_selector(".cell .out svg", timeout=15000)
        run(page, "import time\ntime.sleep(30)")
        page.wait_for_selector("#status:has-text('busy')", timeout=10000)
        tab(page, "code")
        page.click("#interrupt")
        page.wait_for_selector(".cell[data-status='error']", timeout=10000)
        assert "KeyboardInterrupt" in page.inner_text(".cell[data-status='error'] .out")
        sheet(page)
        page.click("#shutdown")
        page.wait_for_selector(
            "#status:has-text('none'), #status:has-text('disconnected')", timeout=15000
        )
        assert not errors
    # Closed on a failure too: an open page keeps its socket until the module's browser goes.
    finally:
        page.close()
