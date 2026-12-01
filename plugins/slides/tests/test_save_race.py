"""Tests of saving while an earlier save's answer is still on its way to the page.

The host stores a deck before the page reads the reply, and the page's next version number
comes only from that reply. The reply is held with `page.route` so the timing is forced.
"""

import re

from helpers import save, until

DECK = "# A\n\nbody\n\n---\n\n# B\n"
DECK_URL = re.compile(r"/plugins/slides/api/save\?")
SAVED = "document.querySelector('#toast')?.textContent === 'Saved'"


def hold_first_save(p, while_held):
    """Run `while_held()` once the host stored the first save and the page has not heard of it.

    Only the first save is routed: a routed request waits for this test's thread, which does not
    serve it while it sleeps in `until`, so a later save must go to the host on its own.
    """

    def hold(route):
        reply = route.fetch()
        while_held()
        route.fulfill(response=reply)

    p.route(DECK_URL, hold, times=1)


def edit_notes(p, text):
    """Type `text` as the speaker notes and leave the field, which commits one edit."""
    p.fill("#notes-ed", text)
    p.locator("#notes-ed").blur()


def test_two_saves_in_quick_succession_both_land_without_a_false_conflict(open_deck, rig):
    p = open_deck(DECK)
    p.wait_for_selector(".slide")

    def second_save_while_the_first_is_unanswered():
        edit_notes(p, "second edit")
        p.keyboard.press("ControlOrMeta+s")  # a save not queued behind the first would PUT now

    hold_first_save(p, second_save_while_the_first_is_unanswered)
    edit_notes(p, "first edit")
    p.keyboard.press("ControlOrMeta+s")
    p.wait_for_function(SAVED)  # also lets the page run the held reply's callback above
    until(lambda: len(rig.saved) == 2)
    assert "second edit" in rig.saved[-1]["text"]
    p.wait_for_selector("#dirty", state="hidden")
    assert "changed on disk" not in p.inner_text("#toast")


def test_an_answer_that_arrives_late_does_not_undo_a_newer_edit(open_deck, rig):
    p = open_deck(DECK)
    p.wait_for_selector(".slide")
    p.click("#autosave")  # the test times its own saves: an idle save of the second edit would
    # reach the disk before the check that the edit is still unsaved
    hold_first_save(p, lambda: edit_notes(p, "second edit"))
    edit_notes(p, "first edit")
    p.keyboard.press("ControlOrMeta+s")
    p.wait_for_function(SAVED)
    p.wait_for_selector("#dirty")  # the second edit is not saved yet
    assert "second edit" in save(p, rig)
