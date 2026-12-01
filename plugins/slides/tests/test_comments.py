"""Comment pins and the comments panel: reply, resolve, delete and orphans."""

import json

from helpers import VIEW, click, ready, tab, until

PRES = "document.querySelector('.deck-root').classList.contains('presenting')"


DECK = """# E
::: block {#a x=10 y=40 w=20 h=12}
alpha
:::
::: block {#b x=60 y=40 w=20 h=12}
beta
:::
"""


A, B = ".slot[data-block=a]", ".slot[data-block=b]"


def sidecar(rig):
    with open(rig.path + ".comments.json") as f:
        return json.load(f)


def open_page(open_deck, text=DECK):
    return ready(open_deck(text, **VIEW))


def test_comments_pins_panel_reply_resolve_delete_and_orphans(open_deck, rig):
    p = open_page(open_deck)
    click(p, A)
    tab(p, "review").click("[data-command='slides.comments']")
    p.wait_for_selector("#comments", state="visible")
    p.fill("#cm-new", "Check the wording")
    p.keyboard.press("Enter")
    p.wait_for_selector(f"{A} .pin")
    assert (
        p.inner_text(f"{A} .pin") == "1"
        and sidecar(rig)["a"][0]["text"] == "Check the wording"
        and sidecar(rig)["a"][0]["resolved"] is False
    )
    p.fill(".cm-reply", "Done in v2")
    p.keyboard.press("Enter")
    p.wait_for_function("document.querySelectorAll('#cm-list .cm').length === 2")
    assert p.inner_text(f"{A} .pin") == "2"
    p.locator("#cm-list .cm >> nth=0").get_by_text("Resolve").click()
    until(lambda: sidecar(rig)["a"][0]["resolved"] is True)
    p.locator("#cm-list .cm >> nth=1").get_by_text("Delete").click()
    until(lambda: len(sidecar(rig)["a"]) == 1)
    p.reload()
    p.wait_for_selector(f"{A} .pin")
    assert "done" in p.get_attribute(f"{A} .pin", "class")  # persisted, all resolved
    p.keyboard.press("F5")
    p.wait_for_function(PRES)
    assert p.evaluate(f"getComputedStyle(document.querySelector('{A} .pin')).display") == "none"
    p.keyboard.press("Escape")
    p.wait_for_function(f"!({PRES})")
    click(p, B)
    p.keyboard.press("Delete")
    click(p, A)
    p.keyboard.press("Delete")  # delete the commented item
    tab(p, "review").click("[data-command='slides.comments']")
    p.wait_for_selector("#cm-list .cmt")
    assert "(item removed)" in p.inner_text("#cm-list") and "a" in sidecar(rig)
