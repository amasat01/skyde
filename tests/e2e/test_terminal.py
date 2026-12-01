"""The terminal dock and terminal blocks: input, output and moving the block."""

from helpers import LOCAL, VIEW, settle, tab, until

DECK = """---
title: x
---
# One
```{terminal}
:x: 10
:y: 40
:w: 80
:h: 40
```

---

# Two
```{media} fig*.png
:x: 10
:y: 30
:w: 40
:h: 40
```
```{code-cell} python
:id: c
:timeout: 5
:x: 55
:y: 30
:w: 40
:h: 30
print(1)
```
"""


def open_page(open_deck, deck=DECK, **kw):
    p = open_deck(deck, **VIEW, **kw)
    p.wait_for_selector(".slide")
    return p


def slide(p, n):
    p.evaluate(f"location.hash = '#/{n}'")
    p.wait_for_function(f"document.querySelector('#pos').textContent.startsWith('{n}/')")
    settle(p)


def test_terminal_dock_opens_closes_sends_and_receives(open_deck):
    p = open_page(open_deck)
    slide(p, 2)
    assert p.is_hidden("#dock")
    p.keyboard.press("t")
    p.wait_for_selector("#dock .xterm")
    until(lambda: p.sent("term_open"))
    o = p.sent("term_open")[0]
    assert o["cols"] > 20 and o["rows"] > 3
    p.host_event({"ev": "term_output", "data": "hello\r\nmv$ "})
    p.wait_for_function("document.querySelector('.xterm-rows')?.textContent.includes('hello')")
    p.click("#dock .xterm")
    p.keyboard.type("ls")
    until(lambda: "ls" in "".join(m["data"] for m in p.sent("term_input")))
    h = p.evaluate("document.querySelector('#dock').offsetHeight")
    b = p.locator("#dock-grip").bounding_box()
    p.mouse.move(b["x"] + 50, b["y"] + 3)
    p.mouse.down()
    p.mouse.move(b["x"] + 50, b["y"] - 80, steps=4)
    p.mouse.up()
    assert p.evaluate("document.querySelector('#dock').offsetHeight") > h + 40 and p.sent(
        "term_resize"
    )
    p.host_event({"ev": "error", "op": "term_open", "msg": "no tmux session"})
    p.wait_for_function(
        "document.querySelector('.xterm-rows')?.textContent.includes('no tmux session')"
    )
    p.host_event({"ev": "term_exit"})
    p.wait_for_function(
        "document.querySelector('.xterm-rows')?.textContent.includes('terminal closed')"
    )
    p.host_event({"ev": "term_exit", "reason": "reader failed: EIO"})
    p.wait_for_function(
        (
            "document.querySelector('.xterm-rows').textContent.includes('terminal closed: reader "
            "failed: EIO')"
        )
    )
    tab(p, "code")
    p.click("#term-btn")
    p.wait_for_selector("#dock", state="hidden")
    assert p.errors == []


def test_terminal_block_places_the_same_live_node_on_a_slide(open_deck, rig):
    rig.set_deck(DECK)  # the host starts on the deck, so that the connection survives
    rig.connect(LOCAL)
    p = open_page(open_deck)
    p.wait_for_selector(".slot[data-terminal] .xterm")
    until(lambda: p.sent("term_open"))
    p.wait_for_function(  # the shell is attached once its prompt is drawn
        "document.querySelector('.slot[data-terminal] .xterm-rows')?.textContent.trim() !== ''"
    )
    rig.op(op="term_input", data="echo kept\n")  # the real shell prints it
    p.wait_for_function(
        "document.querySelector('.slot[data-terminal] .xterm-rows')?.textContent.includes('kept')"
    )
    p.evaluate("document.querySelector('.term-host').__mark = 'm'")
    assert p.is_hidden("#dock")
    p.keyboard.press("t")
    assert p.is_hidden("#dock")  # the slide hosts it
    slide(p, 2)
    assert (
        p.locator(".term-host").count() == 1
        and p.evaluate("document.querySelector('#dock-body .term-host').__mark") == "m"
    )  # docked now: same node
    slide(p, 1)
    assert p.evaluate(
        "document.querySelector('.slot[data-terminal] .term-host').__mark"
    ) == "m" and "kept" in p.inner_text(".xterm-rows")
    assert len(p.sent("term_open")) == 1 and p.errors == []


def test_terminal_block_takes_clicks_and_keys_and_moves_by_its_grip(open_deck):
    p = open_page(open_deck)
    term_sel = ".slot[data-terminal]"
    p.wait_for_selector(term_sel + " .xterm")
    until(lambda: p.sent("term_open"))
    x, y = p.evaluate(
        (
            "(() => { const r = document.querySelector('.slot[data-terminal] "
            ".xterm-screen').getBoundingClientRect(); return [r.x + 40, r.y + 20]; })()"
        )
    )
    p.mouse.click(x, y)
    assert (
        p.evaluate("document.activeElement.classList.contains('xterm-helper-textarea')")
        and p.locator(".slot.sel").count() == 0
    )
    p.keyboard.type("fl x")
    assert "".join(m["data"] for m in p.sent("term_input")) == "fl x"
    assert p.evaluate(
        (
            "!document.querySelector('.deck-root').classList.contains('presenting') && "
            "!document.querySelector('.deck-root').classList.contains('laser')"
        )
    )  # the router never saw them
    p.hover(term_sel)
    b = p.locator(term_sel + " .grip").bounding_box()
    w0 = p.evaluate("document.querySelector('.slot[data-terminal]').style.left")
    p.mouse.move(b["x"] + 5, b["y"] + 5)
    p.mouse.down()
    p.mouse.move(b["x"] + 105, b["y"] + 55, steps=5)
    p.mouse.up()
    p.wait_for_selector(term_sel + ".sel")
    assert (
        p.evaluate("document.querySelector('.slot[data-terminal]').style.left") != w0
        and p.errors == []
    )
    p.evaluate("window.__skydeTest.present()")
    p.wait_for_function("document.querySelector('.deck-root').classList.contains('presenting')")
    p.mouse.click(x + 50, y + 100)
    assert p.evaluate("document.activeElement.classList.contains('xterm-helper-textarea')")
