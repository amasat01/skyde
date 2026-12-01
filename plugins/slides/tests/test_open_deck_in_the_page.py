"""Switching to another deck keeps the kernel.

It asks before losing edits.
"""

import os

from helpers import VIEW, connect

DECK = """# One
```{code-cell} python
:id: a
:x: 5
:y: 30
:w: 50
:h: 40
png
```
<!-- remember the demo -->

---

# Two
Some **bold** text
"""


def write(path, text):
    with open(path, "w") as f:
        f.write(text)


def read(path):
    with open(path) as f:
        return f.read()


def code(p):
    return p.inner_text(".cell[data-cell=a] .cm-content")


def test_open_and_new_deck_keep_the_kernel(open_deck, rig):
    d = rig.dir.name
    os.makedirs(d + "/sub", exist_ok=True)
    write(d + "/other.md", "# The other deck\n")
    write(d + "/sub/deeper.md", "# Deeper\n")
    p = open_deck(DECK, **VIEW)
    connect(p)
    msgs = []
    p.on("dialog", lambda dl: msgs.append(dl.message))
    p.click("#file")
    p.wait_for_selector("#open-list button")
    assert (
        p.locator("#open-list button").all_inner_texts() == ["other.md", "sub/deeper.md", "talk.md"]
        and p.get_attribute("#open-list button[aria-current]", "textContent") is None
    )
    p.click("#open-list button:has-text('other.md')")
    p.wait_for_function("document.querySelector('#file')?.textContent === 'other.md'")
    p.wait_for_function("document.querySelector('#stage')?.textContent.includes('The other deck')")
    assert "idle" in p.inner_text("#status") and not [o for o in rig.ops if o["op"] == "disconnect"]
    assert (
        len([o for o in rig.ops if o["op"] == "connect"]) == 1
    )  # the connection and kernel stayed
    p.click("#file")
    p.click('#bs-nav [data-page="slides.new"]')
    p.fill("#new-name", "fresh")
    p.click("#new-go")
    p.wait_for_function("document.querySelector('#file')?.textContent === 'fresh.md'")
    assert read(d + "/fresh.md") == "# fresh\n"
    p.click("#file")
    p.click('#bs-nav [data-page="slides.new"]')
    p.fill("#new-name", "fresh")
    p.click("#new-go")
    p.wait_for_selector(".toast, #toast.on, #toast:not(:empty)")  # exists: 409 text in the toast
    p.click("#bs-back")
    p.click(".slide h1")
    p.keyboard.press("Escape")
    p.click("#file")
    p.click("#open-list button:has-text('sub/deeper.md')")  # clean deck: no question
    p.wait_for_function("document.querySelector('#file')?.textContent === 'deeper.md'")
    assert not msgs and p.errors == []


def test_unsaved_edits_ask_before_switching(open_deck, rig):
    d = rig.dir.name
    os.makedirs(d, exist_ok=True)
    write(d + "/other.md", "# The other deck\n")
    p = open_deck(DECK.replace("png", "x = 1"), **VIEW)
    msgs = []
    p.on("dialog", lambda dl: msgs.append(dl.message))
    p.click("#autosave")
    p.click(".cell[data-cell=a] .cm-content")
    p.keyboard.type("0")
    p.wait_for_selector("#dirty:not([hidden])")
    p.click("#file")
    p.click("#open-list button:has-text('other.md')")
    p.wait_for_function("document.querySelector('#file')?.textContent === 'other.md'")
    assert any("unsaved" in m for m in msgs)
