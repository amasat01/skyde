"""Tests of the page's visual design.

They cover no external requests, contrast, focus rings, pill popover, presenter cockpit and reduced
motion.
"""

import json
import os
import pathlib
from urllib.parse import urlparse

from helpers import THEME, css, open_presenter, ratio, until

DECK = "# One\n```{code-cell} python\n:id: a\nticker\n```\n"
M = {
    "ev": "metrics",
    "t": 0,
    "cpu": {"pct": 42, "n": 8},
    "ram": {"used": 2 * 2**30, "total": 8 * 2**30},
    "gpus": [{"i": 0, "name": "P2000", "util": 10, "vram_used": 2**30, "vram_total": 5 * 2**30}],
}


def bg(p, sel):
    return p.evaluate(
        (
            "s => { for (let e = document.querySelector(s); e; e = e.parentElement) { const c = "
            "getComputedStyle(e).backgroundColor; if (!c.endsWith(', 0)') && c !== 'transparent') "
            "return c; } }"
        ),
        sel,
    )


def test_design_no_request_leaves_localhost_and_fonts_load(open_deck):
    t = json.loads(json.dumps(THEME))
    t["tokens"]["--font-head"] = "Nixie One"
    t["tokens"]["--font-body"] = "Muli"
    urls = []

    def watch(pg):
        pg.on("request", lambda r: urls.append(r.url))

    p = open_deck(DECK, theme=t, viewport={"width": 1600, "height": 900}, before=watch)
    p.evaluate(
        (
            "Promise.all(['16px \"Inter\"', '16px \"Roboto Mono\"', '20px \"Nixie "
            "One\"', '20px Muli'].map((f) => document.fonts.load(f)))"
        )
    )
    assert p.evaluate(
        (
            "['16px \"Inter\"', '20px \"Nixie One\"', '20px Muli'].every((f) => "
            "document.fonts.check(f))"
        )
    )
    assert urls and all(
        urlparse(u).scheme in ("data", "blob") or urlparse(u).hostname == "127.0.0.1" for u in urls
    ), [u for u in urls if "127.0.0.1" not in u]
    assert any(u.endswith(".woff2") for u in urls)
    assert (
        pathlib.Path(__file__)
        .parents[3]
        .joinpath("frontend/vendor/fonts/LICENSES.txt")
        .read_text()
        .count("Open Font License")
        >= 1
    )


def test_design_contrast_chrome_exhibit_gauges_presenter_notes(open_deck):
    p = open_deck(DECK + "\n<!-- notes text -->\n")
    p.click("#pill")
    p.click("#connect")
    p.wait_for_selector("#status:has-text('idle')")
    p.host_event(M)
    p.keyboard.press("g")
    p.wait_for_selector("#overlay .gauge:not(.na)")
    checks = [
        ("[data-command='slides.run-all']", "color"),
        ("#file", "color"),
        ("#pos", "color"),
        ("#status", "color"),
        ("#pill-host", "color"),
        (".cell .cm-line", "color"),
        (".gauge text", "fill"),
        (".gauge .sub", "color"),
        (".gauge .lab", "color"),
    ]
    for sel, prop in checks:
        # the gauge overlay sits on the chrome, the rest on the element's own backdrop
        back = bg(p, sel) if not sel.startswith(".gauge") else bg(p, "#overlay")
        assert ratio(css(p, sel, prop), back) >= 4.5, (sel, css(p, sel, prop), back)
    pp = open_presenter(p)
    assert (
        ratio(css(pp, "#notes", "color"), bg(pp, "#notes")) >= 4.5
        and ratio(css(pp, "#timer", "color"), bg(pp, "#timer")) >= 4.5
    )
    assert ratio(css(pp, "#pv-cpu", "color"), bg(pp, "#pv-cpu")) >= 4.5


def test_design_exhibit_cell_signal_run_stop(open_deck):
    p = open_deck(DECK, viewport={"width": 1600, "height": 900})
    p.click("#pill")
    p.click("#connect")
    p.wait_for_selector("#status:has-text('idle')")
    assert (
        css(p, ".cm-gutters", "display") == "none"
        and css(p, ".cell .cell-bar", "borderBottomWidth") == "0px"
        and css(p, ".cell .tools", "opacity") == "0.35"
    )
    assert p.get_attribute(".cell .run", "aria-label") == "Run cell" and p.is_disabled(
        ".cell .stop"
    )
    p.click(".cell .run")
    p.wait_for_selector(".cell[data-status=running]")
    assert (
        css(p, ".cell .signal", "animationName") == "travel"
        and css(p, ".cell .signal", "opacity") == "1"
        and p.is_enabled(".cell .stop")
    )
    # USER 2026-11-24: all findings fixed. Stop right after Run must reach the cell, though the
    # host's silent setup may still be ahead of it
    p.click(".cell .stop")
    p.wait_for_selector(".cell[data-status=aborted]")  # Stop sent an interrupt
    assert until(lambda: {"op": "interrupt"} in p.ops()) and p.is_disabled(".cell .stop")


def test_design_editor_style_keeps_header_and_gutters(open_deck):
    p = open_deck("---\ncells: editor\n---\n" + DECK)
    assert css(p, ".cm-gutters", "display") != "none" and p.is_visible(".cell .count")
    q = open_deck("# x\n```{code-cell} python\n:style: editor\nx\n```\n")
    assert q.get_attribute(".cell", "data-style") == "editor"


def test_design_reduced_motion_and_gauge_labels(open_deck):
    p = open_deck(DECK, reduced_motion="reduce")
    p.evaluate("document.querySelector('.cell').dataset.status = 'running'")
    assert (
        css(p, ".cell .signal", "animationName") == "none"
        and css(p, ".cell .signal", "opacity") == "1"
    )
    p.keyboard.press("g")
    p.host_event(M)
    p.wait_for_selector(".gauge[data-key=vram0]:not(.na)")
    assert css(p, ".gauge .arc", "transitionDuration") == "0s"
    assert [
        p.inner_text(f".gauge[data-key={k}] .lab") for k in ("cpu", "ram", "gpu0", "vram0")
    ] == [
        "CPU",
        "Memory",
        "GPU",
        "GPU memory",
    ]
    q = open_deck(DECK)
    q.evaluate("document.querySelector('.cell').dataset.status = 'running'")
    assert css(q, ".cell .signal", "animationName") == "travel"


def test_design_focus_visible_on_chrome(open_deck):
    p = open_deck(DECK)
    # macOS WebKit's Tab skips buttons (Safari's default); Option+Tab visits every control
    tab_key = "Alt+Tab" if os.environ.get("SKYDE_BROWSER", "chrome") == "webkit" else "Tab"
    # the ribbon in Tab order: the quick-access strip, the tabs, then the open tab's groups
    for want in (
        "save-btn",
        "undo-btn",
        "redo-btn",
        "present",
        "file",
        "autosave",
        "ed-switch",
        "pill",
        "tab-file",
        "tab-slides-home",
        "tab-slides-insert",
        "tab-slides-design",
        "tab-slides-animations",
        "tab-slides-slide-show",
        "tab-code",
        "tab-slides-review",
        "tab-view",
        "rb-collapse",
        "slides.cut",
        "slides.copy",
        "slides.paste",
        "new",
        "slides.duplicate-slide",
        "slides.delete-slide",
    ):
        p.keyboard.press(tab_key)
        # a host control by its id, a plugin's ribbon control by its command
        focused = (
            "(() => { const e = document.activeElement; return e.id || e.dataset.command; })()"
        )
        assert p.evaluate(focused) == want
        sel = f"[data-command='{want}']" if want.startswith("slides.") else f"#{want}"
        assert css(p, sel, "outlineStyle") == "solid"
        assert css(p, sel, "outlineWidth") == "2px"


def test_design_pill_popover_and_status(open_deck):
    p = open_deck(DECK)
    assert p.is_hidden("#sheet") and p.inner_text("#pill-host") == "local"
    p.click("#pill")
    assert p.is_visible("#sheet") and p.get_attribute("#pill", "aria-expanded") == "true"
    hint = "Python with ipykernel, or its environment folder (venv, conda)"  # both are taken
    assert p.get_attribute("#python", "placeholder") == hint
    p.keyboard.press("Escape")
    assert p.is_hidden("#sheet") and p.evaluate("document.activeElement.id") == "pill"
    assert p.inner_text("#file") == "talk.md"


def test_design_presenter_cockpit_state_and_metrics(open_deck):
    p = open_deck(DECK)
    p.click("#pill")
    p.click("#connect")
    p.wait_for_selector("#status:has-text('idle')")
    pp = open_presenter(p)
    pp.wait_for_function("document.querySelector('#pv-state')?.textContent === 'idle'")
    p.host_event(M)
    pp.wait_for_function("document.querySelector('#pv-cpu')?.textContent === 'CPU 42%'")
    assert (
        pp.inner_text("#pv-gpu") == "GPU 10%"
        and pp.get_attribute("#pv-dot", "data-s") == "idle"
        and not [
            o for o in p.ops() if o["op"] not in ("connect", "list_pythons", "setup", "watch_files")
        ]
    )
