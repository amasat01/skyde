"""The message bar: an info message fades by itself, an error message stays until it is closed."""

from helpers import EDITOR_DECK, VIEW, ready

SHOWN = "#toast.on"
INFO_LIFE_MS = 2500  # runtime.js: how long an info message stays


def say(p, text, level):
    """Show `text` through the host's own toast function."""
    p.evaluate(
        "([text, level]) => import('/runtime.js').then((m) => m.toast(text, { level }))",
        [text, level],
    )


def test_an_info_message_fades_by_itself_and_has_no_close_button(open_deck):
    p = ready(open_deck(EDITOR_DECK, **VIEW))
    say(p, "Saved", "info")
    p.wait_for_selector(SHOWN)
    assert p.locator("#toast .toast-close").count() == 0
    p.wait_for_selector(SHOWN, state="detached", timeout=INFO_LIFE_MS + 2000)


def test_an_error_message_stays_until_its_close_button_is_pressed(open_deck):
    p = ready(open_deck(EDITOR_DECK, **VIEW))
    say(p, "Couldn't save: disk full", "error")
    p.wait_for_selector(SHOWN)
    p.wait_for_timeout(INFO_LIFE_MS + 1500)
    assert p.is_visible(SHOWN) and p.get_attribute("#toast", "role") == "alert"
    p.click("#toast .toast-close")
    p.wait_for_selector(SHOWN, state="detached")
    assert p.evaluate("document.getElementById('toast').inert")


def test_escape_closes_a_focused_error_message(open_deck):
    p = ready(open_deck(EDITOR_DECK, **VIEW))
    say(p, "Export failed: no space", "error")
    p.focus("#toast .toast-close")
    p.keyboard.press("Escape")
    p.wait_for_selector(SHOWN, state="detached")
    assert not p.evaluate("document.getElementById('toast').contains(document.activeElement)")


def test_a_new_message_replaces_a_shown_error(open_deck):
    p = ready(open_deck(EDITOR_DECK, **VIEW))
    say(p, "Couldn't save: disk full", "error")
    say(p, "Saved", "info")
    p.wait_for_function("document.getElementById('toast').textContent === 'Saved'")
    assert not p.evaluate("document.getElementById('toast').inert")
