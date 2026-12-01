"""Tests of saving with the keyboard.

The deck text and outputs are written, failures are shown, cached outputs are marked.
"""

from helpers import at, connect, until

DECK = """# One
<!-- notes for one -->

---

# Two
```{code-cell} python
:id: a
x = 1
```
<!-- notes for two
second line -->

---

# Three
```{code-cell} python
:id: b
y = 2
```
"""


def test_save_cmd_s_splices_and_sends_outputs(open_deck, rig):
    p = open_deck(DECK)
    p.keyboard.press("ArrowRight")
    at(p, "2/3")
    connect(p)
    p.click(".cell .cm-content")
    p.keyboard.press("ControlOrMeta+a")
    p.keyboard.type("stream")
    p.keyboard.press("Control+Enter")
    p.wait_for_selector(".cell[data-status=ok]")
    p.keyboard.press("ControlOrMeta+s")
    p.wait_for_function("document.querySelector('#toast')?.textContent === 'Saved'")
    body = rig.saved[-1]
    assert body["text"] == DECK.replace("x = 1", "stream")
    assert (
        body["outputs"]["a"][0]["content"]["text"].startswith("hello")
        and "b" not in body["outputs"]
    )
    assert rig.deck["text"] == body["text"]
    n = len(rig.saved)
    p.keyboard.press("ControlOrMeta+s")
    until(lambda: len(rig.saved) == n + 1)  # a second save splices from refreshed offsets
    assert rig.saved[-1]["text"] == body["text"]


def test_cached_outputs_badge_until_rerun(open_deck):
    out = {
        "a": [
            {
                "ev": "output",
                "cell": "a",
                "type": "stream",
                "content": {"name": "stdout", "text": "old result\n"},
            }
        ]
    }
    p = open_deck(DECK, outputs=out)
    p.keyboard.press("ArrowRight")
    at(p, "2/3")
    assert (
        "old result" in p.inner_text(".cell .out")
        and p.is_visible(".cell .badge")
        and p.inner_text(".cell .badge").startswith("Last run")
    )
    assert p.evaluate("getComputedStyle(document.querySelector('.cell .out')).opacity") == "0.5"
    connect(p)
    p.click(".cell .run")
    p.wait_for_selector(".cell[data-status=ok]")
    assert not p.is_visible(".cell .badge") and "old result" not in p.inner_text(".cell .out")
