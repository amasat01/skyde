"""Tests of the folder popover.

They cover browsing into a folder, using it and connecting with or without a working directory.
"""

from helpers import LOCAL, VIEW, plant_listing, until

DECK = "---\ntitle: x\n---\n# One\n"


def open_page(open_deck):
    p = open_deck(DECK, **VIEW)
    p.wait_for_selector(".slide")
    return p


def test_browse_enters_a_folder_uses_it_and_connect_sends_cwd(open_deck, rig):
    home = plant_listing(rig.world)
    p = open_page(open_deck)
    rig.connect(LOCAL)
    p.click("#pill")
    p.click("#browse")
    until(lambda: p.sent("list_dir"))
    assert p.sent("list_dir")[-1]["target"] == {"kind": "local", "host": ""}
    p.wait_for_selector("#dirs button:has-text('proj')")
    assert (
        p.inner_text("#dirs .dpath") == home
        and "py" in p.get_attribute("#dirs .f.py", "class")
        and p.locator("#dirs .f").count() == 4  # the two planted files and the deck's own two
    )
    assert p.evaluate(
        "getComputedStyle(document.querySelector('#dirs .f.py')).fontWeight"
    ) != p.evaluate("getComputedStyle(document.querySelector('#dirs .f:not(.py)')).fontWeight")
    p.click("#dirs button:has-text('proj')")
    until(lambda: len(p.sent("list_dir")) == 2)
    assert p.sent("list_dir")[-1]["path"] == f"{home}/proj"
    p.wait_for_function(f"document.querySelector('#dirs .dpath')?.textContent === '{home}/proj'")
    p.click("#dirs button:has-text('..')")
    until(lambda: len(p.sent("list_dir")) == 3)
    assert p.sent("list_dir")[-1]["path"] == home
    p.wait_for_function(f"document.querySelector('#dirs .dpath')?.textContent === '{home}'")
    p.click("#dirs button:has-text('proj')")
    p.wait_for_function(f"document.querySelector('#dirs .dpath')?.textContent === '{home}/proj'")
    p.click("#dirs button:has-text('Use this folder')")
    assert p.input_value("#cwd") == f"{home}/proj" and p.is_hidden("#dirs")
    p.click("#connect")
    until(lambda: p.sent("connect"))
    assert p.sent("connect")[-1]["target"]["cwd"] == f"{home}/proj"
    p.wait_for_selector("#status:has-text('idle')")
    assert p.errors == []


def test_no_folder_sends_no_cwd_and_pill_shows_it(open_deck):
    p = open_page(open_deck)
    p.click("#pill")
    p.click("#connect")
    until(lambda: p.sent("connect"))
    assert "cwd" not in p.sent("connect")[-1]["target"]
    p.wait_for_selector("#status:has-text('idle')")
    p.evaluate("1")
    p.host_event(
        {
            "ev": "state",
            "conn": "connected",
            "kernel": "idle",
            "target": {"host": ""},
            "detail": "",
            "cwd": "/srv/talk",
        }
    )
    p.wait_for_function("document.querySelector('#pill')?.title.endsWith('/srv/talk')")
    assert p.get_attribute("#pill", "title") == "local · /srv/talk"
