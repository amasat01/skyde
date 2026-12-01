"""Drafts: unsaved edits are stored and offered back, or discarded."""

from helpers import THEME

DECK = "# One\n```{code-cell} python\n:id: a\nstream\n```\n\n---\n\n# Two\nsecond slide\n"


def edit(p, code):
    p.click(".cell .cm-content")
    p.keyboard.press("ControlOrMeta+a")
    p.keyboard.type(code)


def test_draft_is_stored_and_offered_back(open_deck, rig):
    p = open_deck(DECK)
    p.click("#autosave")  # drafts matter when autosave is off (it would save and clear the draft)
    edit(p, "x = 42")
    p.wait_for_function(
        "Object.keys(localStorage).some((k) => k.startsWith('skyde.plugin.slides.draft.'))",
        timeout=6000,
    )
    d = p.evaluate(
        (
            "(() => { const k = Object.keys(localStorage)"
            ".find((k) => k.startsWith('skyde.plugin.slides.draft.')); "
            "return JSON.parse(localStorage[k]) })()"
        )
    )
    assert "x = 42" in d["text"] and d["ts"] > 0
    p.reload()
    p.wait_for_selector("#draft")
    p.click("#draft [data-a=restore]")
    p.wait_for_function("document.querySelector('.cell .cm-content')?.innerText.includes('x = 42')")
    assert p.is_visible("#dirty")
    p.keyboard.press("ControlOrMeta+s")
    p.wait_for_function("document.querySelector('#toast')?.textContent === 'Saved'")
    p.wait_for_function(
        "!Object.keys(localStorage).some((k) => k.startsWith('skyde.plugin.slides.draft.'))",
        timeout=6000,
    )


def test_draft_discard_clears_it(open_deck):
    p = open_deck(DECK)
    key = p.evaluate("document.querySelector('#file').textContent")
    p.evaluate(
        (
            "([k, t]) => localStorage.setItem(k, JSON.stringify({text: t, version: 1, ts: "
            "Date.now()}))"
        ),
        [f"skyde.plugin.slides.draft.{key}", "# Other\n"],
    )
    p.reload()
    p.wait_for_selector("#draft")
    p.click("#draft [data-a=discard]")
    assert not p.query_selector("#draft")
    assert p.evaluate("(k) => localStorage.getItem(k)", f"skyde.plugin.slides.draft.{key}") is None


def test_the_draft_timer_waits_until_the_deck_is_built(open_deck):
    """A slow theme must not let the first draft snapshot run before the slides exist."""
    errors = []

    def slow_theme(page):
        page.on("pageerror", lambda e: errors.append(f"{e}\n{e.stack}"))

        def hold(route):
            page.wait_for_timeout(3600)  # longer than the 3 s between two draft snapshots
            route.continue_()

        page.route("**/plugins/slides/api/theme*", hold)

    open_deck("# One\n", theme=THEME, before=slow_theme)
    assert errors == []
