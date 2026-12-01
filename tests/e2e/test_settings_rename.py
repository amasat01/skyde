"""A device's page settings kept under an earlier release's `mv.` prefix move to `skyde.`."""

from helpers import VIEW, until

DECK = "---\ntitle: x\n---\n# One\n"


def test_settings_of_an_earlier_release_move_to_the_new_prefix_and_never_replace_a_new_one(
    open_deck,
):
    p = open_deck(DECK, **VIEW)
    p.wait_for_selector(".slide")
    p.evaluate(
        "localStorage.setItem('mv.mode', 'dark'); localStorage.setItem('mv.theme', 'old');"
        "localStorage.setItem('skyde.theme', 'new')"
    )
    p.reload()
    p.wait_for_selector(".slide")
    until(lambda: p.evaluate("localStorage.getItem('skyde.mode')") == "dark")
    assert p.evaluate("localStorage.getItem('skyde.theme')") == "new"
    assert p.evaluate("Object.keys(localStorage).filter((k) => k.startsWith('mv.'))") == []
