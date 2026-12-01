"""Tests of Python editing in a code cell.

They cover 4-space indent, Tab / Shift+Tab, auto-indent after ':', Backspace by one level.
"""

DECK = """# One
```{code-cell} python
:id: a
x = 1
```
"""


def code(p):
    return p.evaluate(
        "[...document.querySelectorAll('.cell .cm-line')].map((l) => l.textContent).join('\\n')"
    )


def test_tab_shift_tab_enter_and_backspace(open_deck):
    p = open_deck(DECK)
    p.click(".cell .cm-line")
    p.keyboard.press("Meta+a")
    p.keyboard.type("def f():")
    p.keyboard.press("Enter")
    p.keyboard.type("if x:")
    p.keyboard.press("Enter")
    p.keyboard.type("y")
    assert code(p) == "def f():\n    if x:\n        y"  # Enter after ':' adds one 4-space level
    p.keyboard.press("Enter")
    p.keyboard.press("Backspace")  # Backspace in leading spaces removes one level
    p.keyboard.type("z")
    assert code(p).splitlines()[-1] == "    z"
    p.keyboard.press("Home")
    p.keyboard.press("Tab")
    assert code(p).splitlines()[-1] == "        z"  # Tab at the line start: next stop
    p.keyboard.press("Shift+Tab")
    p.keyboard.press("Shift+Tab")
    assert code(p).splitlines()[-1] == "z"  # one level back each
    p.keyboard.press("End")
    p.keyboard.type("ab")
    p.keyboard.press("Tab")
    assert code(p).splitlines()[-1] == "zab "  # col 3 -> 4
    p.keyboard.press("Meta+a")
    p.keyboard.press("Tab")  # a selection indents every line
    assert code(p).splitlines() == ["    def f():", "        if x:", "            y", "    zab "]
    assert p.evaluate("document.activeElement.closest('.cell') !== null")  # Tab stayed in the cell
