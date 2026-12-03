"""The deck's `kernel` key: it fills the connection sheet, and the pill shows the folder in use.

The oracle is the `connect` op the page sends and the DOM, never the page's own bookkeeping.
"""

from helpers import VIEW, until

KEY = "kernel: {host: h100, python: ~/envs/x/bin/python, folder: ~/project}"
DECK = f"---\n{KEY}\n---\n# One\n"


def state(p, cwd, host="h100"):
    """Tell the page the kernel is connected in `cwd`."""
    p.host_event(
        {
            "ev": "state",
            "conn": "connected",
            "kernel": "idle",
            "target": {"host": host},
            "detail": "",
            "cwd": cwd,
        }
    )


def test_the_connection_sheet_takes_the_decks_kernel_members(open_deck):
    p = open_deck(DECK, **VIEW)
    p.wait_for_selector(".slide")
    p.click("#pill")
    assert p.input_value("#host") == "h100"
    assert p.input_value("#python") == "~/envs/x/bin/python"
    assert p.input_value("#cwd") == "~/project"
    assert p.is_visible("#from-deck")


def test_a_connect_sends_the_decks_host_python_and_folder(open_deck):
    p = open_deck(DECK, **VIEW)
    p.wait_for_selector(".slide")
    p.click("#pill")
    p.click("#connect")
    until(lambda: p.sent("connect"))
    target = p.sent("connect")[-1]["target"]
    assert (target["host"], target["python"], target["cwd"]) == (
        "h100",
        "~/envs/x/bin/python",
        "~/project",
    )


def test_a_field_the_user_edits_wins_over_the_deck_for_that_connect(open_deck):
    p = open_deck(DECK, **VIEW)
    p.wait_for_selector(".slide")
    p.click("#pill")
    p.fill("#cwd", "~/other")
    p.press("#cwd", "Tab")
    p.click("#connect")
    until(lambda: p.sent("connect"))
    target = p.sent("connect")[-1]["target"]
    assert target["cwd"] == "~/other" and target["python"] == "~/envs/x/bin/python"


def test_the_pill_shows_the_last_two_parts_of_the_kernels_folder(open_deck):
    p = open_deck("# One\n", **VIEW)
    p.wait_for_selector(".slide")
    state(p, "/home/me/work/talk", host="")
    p.wait_for_function("document.querySelector('#pill-cwd')?.textContent === 'work/talk'")
    assert not p.get_attribute("#pill", "data-warn") and p.is_hidden("#cwd-warn")


def test_a_kernel_in_another_folder_than_the_deck_asks_warns_and_reconnects_there(open_deck):
    p = open_deck(DECK, **VIEW)
    p.wait_for_selector(".slide")
    state(p, "/home/me/elsewhere")
    p.wait_for_selector("#pill[data-warn]")
    p.click("#pill")
    assert (
        p.inner_text("#cwd-warn-text")
        == "The kernel runs in /home/me/elsewhere, the deck asks for ~/project"
    )
    p.click("#cwd-fix")
    until(lambda: p.sent("connect"))
    assert p.sent("connect")[-1]["target"]["cwd"] == "~/project"
    state(p, "/home/me/project")
    p.wait_for_selector("#pill:not([data-warn])")
