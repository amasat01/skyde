"""Find and replace across slides, as one undo step."""

from helpers import VIEW, ready, save, until

FIND = """# Alpha one
::: block {#a x=10 y=40 w=40 h=15}
alpha two
:::
```{code-cell} python
:id: c
:x: 55
:y: 40
:w: 40
:h: 25
print("alpha")
```

<!-- say alpha -->

---
# Beta alpha
"""


Q = "#find-q"


def hl(p, name="find"):
    return p.evaluate(f"CSS.highlights.get('{name}')?.size || 0")


def test_find_marks_matches_steps_through_slides_and_replaces_as_one_undo_step(open_deck, rig):
    p = ready(open_deck(FIND, **VIEW))
    p.keyboard.press("ControlOrMeta+f")
    p.wait_for_selector(Q, state="visible")
    p.keyboard.type("alpha")
    p.wait_for_function("document.querySelector('#find-n')?.textContent === '1 / 5'")
    until(
        lambda: hl(p) == 3 and hl(p, "find-cur") == 1
    )  # title, block, cell code on this slide; notes are not on the stage
    for _ in range(4):
        p.keyboard.press("Enter")
    p.wait_for_function("document.querySelector('#pos')?.textContent.startsWith('2/')")
    assert p.inner_text("#find-n") == "5 / 5"
    p.keyboard.press("Shift+Enter")
    p.wait_for_function("document.querySelector('#pos')?.textContent.startsWith('1/')")
    p.keyboard.press("Escape")
    assert p.is_hidden("#find") and hl(p) == 0
    p.keyboard.press("ControlOrMeta+Alt+f")
    p.wait_for_selector("#find-r", state="visible")
    p.fill(Q, "alpha")
    p.fill("#find-r", "OMEGA")
    p.click("#find-all")
    until(lambda: "alpha" not in save(p, rig).replace('print("alpha")', ""))
    t = save(p, rig)
    assert (
        t.count("OMEGA") == 5 and "# OMEGA one" in t and "say OMEGA" in t and 'print("OMEGA")' in t
    )
    p.locator("body").click(position={"x": 5, "y": 5})
    p.keyboard.press("ControlOrMeta+z")
    assert save(p, rig).lower().count("alpha") == 5 and "OMEGA" not in save(p, rig)  # one step back


def test_find_replace_one_goes_to_the_next_match(open_deck, rig):
    p = ready(open_deck(FIND, **VIEW))
    p.keyboard.press("ControlOrMeta+Alt+f")
    p.fill(Q, "alpha")
    p.fill("#find-r", "x")
    p.click("#find-one")
    t = save(p, rig)
    assert t.lower().count("alpha") == 4 and "# x one" in t
