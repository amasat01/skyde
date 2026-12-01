"""The Insert and Animations ribbon commands: Table, QR, Transition and Morph code."""

import re

from helpers import VIEW, click_item, ready, save, tab, until

TWO_SLIDES = """# One

```{code-cell} python
:id: first
:x: 10
:y: 30
:w: 40
:h: 30
a = 1
```

---

# Two

```{code-cell} python
:id: second
:x: 10
:y: 30
:w: 40
:h: 30
b = 2
```
"""


def editor(open_deck, text="# One\n\n---\n\n# Two\n"):
    return ready(open_deck(text, **VIEW))


def go_to_slide(p, n):
    """Show slide `n` (1-based) of the deck through its thumbnail."""
    p.click(f"#thumbs .th >> nth={n - 1}")
    p.wait_for_function(f"document.querySelector('#pos').textContent.startsWith('{n}/')")


def select_cell(p, cell_id):
    """Select the code cell `cell_id` by the grip that shows on hover (the editor takes clicks)."""
    p.hover(f".slot[data-for={cell_id}]")
    p.click(f".slot[data-for={cell_id}] .grip")
    p.wait_for_selector(f".slot[data-for={cell_id}].sel")


def transitions(text):
    """The `transition:` values of the saved deck, slide by slide (the format test parses them)."""
    return re.findall(r"^transition: (\w+)$", text, re.M)


def test_table_size_picker_inserts_a_table_and_the_table_tab_selects_it(open_deck, rig):
    p = editor(open_deck)
    tab(p, "insert").click("[data-command='slides.insert-table']")
    p.hover("#tblsize .ts-cell[data-r='1'][data-c='2']")
    assert p.inner_text("#tblsize .ts-label") == "2 rows × 3 columns"
    p.click("#tblsize .ts-cell[data-r='1'][data-c='2']")
    assert p.locator("#tblsize").count() == 0
    p.wait_for_selector("#tab-slides-table", state="visible")
    assert p.locator(".slot.sel table th").count() == 3
    assert p.locator(".slot.sel table tr").count() == 2
    assert "| Column 1 | Column 2 | Column 3 |" in save(p, rig)
    assert p.errors == []


def test_escape_closes_the_table_size_picker_and_inserts_nothing(open_deck):
    p = editor(open_deck)
    items = p.locator(".slot").count()
    tab(p, "insert").click("[data-command='slides.insert-table']")
    p.wait_for_selector("#tblsize")
    p.keyboard.press("Escape")
    p.wait_for_selector("#tblsize", state="detached")
    assert p.locator(".slot").count() == items
    assert p.errors == []


def test_qr_menu_inserts_the_remote_the_audience_and_a_link_item(open_deck, rig):
    p = editor(open_deck)
    tab(p, "insert").click("[data-command='slides.insert-qr']")
    click_item(p, "Phone remote")
    p.wait_for_selector("#tab-slides-qr", state="visible")
    assert "QR code appears here while presenting" in p.inner_text(".slot[data-qr].sel")
    tab(p, "insert").click("[data-command='slides.insert-qr']")
    click_item(p, "Audience link")
    tab(p, "insert").click("[data-command='slides.insert-qr']")
    click_item(p, "A link")
    p.fill("#ask-in", "https://example.org/talk")
    p.press("#ask-in", "Enter")
    until(lambda: p.locator(".slot[data-qr]").count() == 3)
    text = save(p, rig)
    assert re.findall(r"^:(for|url): (\S+)$", text, re.M) == [
        ("for", "remote"),
        ("for", "audience"),
        ("url", "https://example.org/talk"),
    ]
    assert p.errors == []


def test_transition_group_shows_the_slides_transition_and_writes_it(open_deck, rig):
    p = editor(open_deck, "# One\n\n---\ntransition: fade\n---\n\n# Two\n")
    tab(p, "animations")
    pressed = "[data-command='slides.transition-{}']"
    assert p.get_attribute(pressed.format("morph"), "aria-pressed") == "true"
    go_to_slide(p, 2)
    until(lambda: p.get_attribute(pressed.format("fade"), "aria-pressed") == "true")
    p.click(pressed.format("push"))
    until(lambda: p.get_attribute(pressed.format("push"), "aria-pressed") == "true")
    assert transitions(save(p, rig)) == ["push"]
    p.click(pressed.format("morph"))
    until(lambda: p.get_attribute(pressed.format("morph"), "aria-pressed") == "true")
    assert transitions(save(p, rig)) == []
    p.click(pressed.format("none"))
    assert transitions(save(p, rig)) == ["none"]
    assert p.errors == []


def test_apply_transition_to_all_slides_is_one_undo_step(open_deck, rig):
    p = editor(open_deck, "# One\n\n---\n\n# Two\n\n---\n\n# Three\n")
    tab(p, "animations").click("[data-command='slides.transition-fade']")
    p.click("[data-command='slides.transition-all']")
    assert transitions(save(p, rig)) == ["fade"] * 3
    p.wait_for_selector("#dirty", state="hidden")  # the save's reply is read
    p.keyboard.press("ControlOrMeta+z")
    assert transitions(save(p, rig)) == ["fade"]
    assert p.errors == []


def test_morph_code_menu_sets_and_clears_morph_from(open_deck, rig):
    p = editor(open_deck, TWO_SLIDES)
    tab(p, "animations")
    morph = "[data-command='slides.morph-from']"
    assert p.is_disabled(morph)  # slide one has no previous slide
    go_to_slide(p, 2)
    assert p.is_disabled(morph)  # no code cell is selected yet
    select_cell(p, "second")
    tab(p, "animations")  # selecting the cell brought its own tab to the front
    until(lambda: p.is_enabled(morph))
    p.click(morph)
    click_item(p, "first")
    assert ":morph-from: first\n" in save(p, rig)
    p.click(morph)
    click_item(p, "None")
    assert "morph-from" not in save(p, rig)
    assert p.errors == []
