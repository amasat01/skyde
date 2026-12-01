"""The ribbon: tabs and their groups, the quick-access strip, contextual tabs, collapse and fit."""

import pytest
from helpers import DECK_TABS, VIEW, click, css, open_edit, prefer, tab

DECK = """# T
::: shape {#s x=5 y=40 w=15 h=15 kind=rect}
:::
::: block {#pic x=25 y=40 w=15 h=15}
![](fig.png)
:::
::: block {#tbl x=45 y=40 w=20 h=15}
| a | b |
|---|---|
| 1 | 2 |
:::
```{code-cell} python
:id: c
:x: 5
:y: 65
:w: 40
:h: 20
print(1)
```
```{qr}
:for: remote
:x: 70
:y: 40
:w: 20
:h: 30
```
"""
SELECTABLE = {
    ".slot[data-block=s]": "Shape",
    ".slot[data-block=pic]": "Picture",
    ".slot[data-block=tbl]": "Table",
    ".slot[data-for=c] .grip": "Code cell",
    ".slot[data-qr]": "QR",
}
GROUPS = {
    "home": ["Clipboard", "Slides"],
    "insert": ["Items"],
    "design": ["Template", "Background", "Layout", "Slide size"],
    "animations": ["Appear", "Transition", "Code"],
    "slideshow": ["Start", "Share", "Export"],
    "code": ["Kernel", "Terminal", "Cells"],
    "review": ["Find", "Check"],
    "view": ["Panels", "Deck", "Zoom", "Canvas"],
}
# every control the top bar held before the ribbon, and the tab that now shows it ("" = always)
PRE_RIBBON = {
    "#pick": "insert",
    "[data-command='slides.shape']": "insert",
    "#term-btn": "code",
    "[data-command='slides.prepare']": "slideshow",
    "#present": "",
    "[data-command='slides.run-all']": "code",
    "#interrupt": "code",
    "#restart": "code",
    "#autosave": "",
    "[data-command='slides.export']": "slideshow",
    "#appearance-btn": "",
    "#pill": "",
    "#ptoggle": "view",
    "[data-command='slides.notes']": "view",
}
THEMES = ["glass", "expressive"]


def select_item(p, selector):
    """Click an item's selecting part; a cell's grip shows only while the pointer is on the cell."""
    p.hover(selector.removesuffix(" .grip"))
    click(p, selector)


def groups(p):
    """The names of the groups the open tab shows."""
    return p.evaluate(
        "[...document.querySelectorAll('#rgroups [role=tabpanel]:not([hidden]) .rb-group')]"
        ".filter((g) => g.getClientRects().length).map((g) => g.getAttribute('aria-label'))"
    )


@pytest.mark.parametrize("name", GROUPS)
def test_each_tab_shows_its_groups(open_deck, name):
    p = tab(open_edit(open_deck, DECK), name)
    assert groups(p) == GROUPS[name]
    assert p.get_attribute(f"#tab-{DECK_TABS.get(name, name)}", "aria-selected") == "true"
    assert p.locator("#rgroups [role=tabpanel]:visible").count() == 1


@pytest.mark.parametrize("control", PRE_RIBBON)
def test_every_pre_ribbon_control_is_reachable(open_deck, control):
    p = open_edit(open_deck, DECK)
    if PRE_RIBBON[control]:
        tab(p, PRE_RIBBON[control])
    assert p.is_visible(control)


def test_the_insert_buttons_and_the_strip_do_what_they_did(open_deck):
    p = tab(open_edit(open_deck, DECK), "insert")
    p.click("[data-command='slides.insert-text']")
    p.wait_for_selector(".slot[data-block]:has-text('Text')")
    p.click("#undo-btn")
    p.wait_for_function(
        "!document.querySelector('.slot[data-block]:not([data-block=s])')?.textContent.includes('Text')"
    )
    p.click("#redo-btn")
    p.wait_for_selector(".slot[data-block]:has-text('Text')")
    p.click("#autosave")
    assert p.get_attribute("#autosave", "aria-pressed") == "false"
    p.click("[data-command='slides.shape']")
    assert p.is_visible("#menu")
    tab(p, "code").click("#term-btn")
    assert p.get_attribute("#term-btn", "aria-pressed") == "true"


def test_save_in_the_strip_saves_the_deck(open_deck, rig):
    p = tab(open_edit(open_deck, DECK), "insert")
    p.click("[data-command='slides.insert-text']")
    p.wait_for_selector("#dirty", state="visible")
    p.click("#save-btn")
    p.wait_for_selector("#dirty", state="hidden")


@pytest.mark.parametrize("selector", SELECTABLE)
def test_a_contextual_tab_follows_the_selection(open_deck, selector):
    p = tab(open_edit(open_deck, DECK), "insert")
    item_tab = f"#tab-slides-{SELECTABLE[selector].lower().replace(' ', '-')}"  # one per kind
    assert p.is_hidden(item_tab)
    select_item(p, selector)
    p.wait_for_selector(item_tab, state="visible")
    assert p.inner_text(item_tab) == SELECTABLE[selector]
    assert p.get_attribute(item_tab, "aria-selected") == "true"
    assert "Item" in groups(p)
    p.keyboard.press("Escape")
    p.wait_for_selector(item_tab, state="hidden")
    assert p.get_attribute("#tab-slides-insert", "aria-selected") == "true"


def test_the_deck_tabs_keep_their_order_and_the_selection_tab_sits_at_the_far_right(open_deck):
    p = open_edit(open_deck, DECK)
    select_item(p, ".slot[data-block=s]")
    p.wait_for_selector("#tab-slides-shape", state="visible")
    strip = p.evaluate(
        "[...document.querySelectorAll('#rtabs [role=tab][data-tab]:not([hidden])')]"
        ".map((t) => t.textContent.trim())"
    )
    assert strip == [
        "Home",
        "Insert",
        "Design",
        "Animations",
        "Slide Show",
        "Code",
        "Review",
        "View",
        "Shape",
    ]


@pytest.mark.parametrize("command", ["section", "shape", "appear", "template", "export"])
def test_a_ribbon_button_that_opens_a_menu_says_so(open_deck, command):
    p = open_edit(open_deck, DECK)
    assert p.get_attribute(f"[data-command='slides.{command}']", "aria-haspopup") == "menu"


def test_the_item_tab_shows_the_groups_of_its_kind(open_deck):
    p = open_edit(open_deck, DECK)
    select_item(p, ".slot[data-for=c] .grip")
    p.wait_for_selector("[data-command='slides.run-cell']", state="visible")
    assert p.is_hidden("[data-command='slides.qr-style']")
    click(p, ".slot[data-qr]")
    p.wait_for_selector("[data-command='slides.qr-style']", state="visible")
    assert p.is_hidden("[data-command='slides.run-cell']")


def test_the_item_tab_edits_the_selection(open_deck):
    p = open_edit(open_deck, DECK)
    click(p, ".slot[data-block=s]")
    p.wait_for_selector("[data-command='slides.delete-item']:visible", state="visible")
    p.click("[data-command='slides.delete-item']:visible")
    p.wait_for_selector(".slot[data-block=s]", state="detached")


def chevron(p):
    """(label, aria-expanded, which way the arrow is turned) of the ribbon's collapse chevron."""
    turn = p.evaluate("getComputedStyle(document.querySelector('#rb-collapse')).transform")
    # the oracle: a half turn is the matrix (-1, 0, 0, -1), no turn is "none"
    way = "upright" if turn == "none" else "rotate180" if turn.startswith("matrix(-1,") else turn
    return (
        p.get_attribute("#rb-collapse", "aria-label"),
        p.get_attribute("#rb-collapse", "aria-expanded"),
        way,
    )


def test_a_double_click_on_the_tab_and_the_chevron_collapse_the_ribbon_and_it_stays(open_deck):
    p = open_edit(open_deck, DECK)
    assert p.is_visible("#rgroups")
    p.dblclick("#tab-slides-home")
    assert p.is_hidden("#rgroups")
    p.reload()
    p.wait_for_selector("#thumbs .th")
    assert p.is_hidden("#rgroups")
    assert chevron(p) == ("Expand the ribbon", "false", "rotate180")
    p.click("#rb-collapse")
    assert p.is_visible("#rgroups")
    assert chevron(p) == ("Collapse the ribbon", "true", "upright")
    p.reload()
    p.wait_for_selector("#thumbs .th")
    assert p.is_visible("#rgroups")


@pytest.mark.parametrize("theme", THEMES)
@pytest.mark.parametrize("mode", ["light", "dark"])
@pytest.mark.parametrize("size", [(1280, 800), (1600, 900)])
def test_every_ribbon_control_sits_inside_the_ribbon_in_one_row_of_groups(
    open_deck, theme, mode, size
):
    p = open_deck(
        DECK,
        before=prefer(theme, mode),
        viewport={"width": size[0], "height": size[1]},
        color_scheme=mode,
    )
    p.wait_for_selector("#thumbs .th")
    for name in [*GROUPS, "item"]:
        if name == "item":
            click(p, ".slot[data-block=s]")
            p.wait_for_selector("#tab-slides-shape", state="visible")
        else:
            tab(p, name)
        outside = p.evaluate(
            """() => {
              const bar = document.getElementById('top').getBoundingClientRect();
              const tops = new Set();
              const stray = [...document.querySelectorAll('#top :is(button, select, input, i)')]
                .filter((e) => e.getClientRects().length)
                .filter((e) => { const r = e.getBoundingClientRect();
                  return r.left < bar.left - 0.5 || r.right > bar.right + 0.5
                    || r.top < bar.top - 0.5 || r.bottom > bar.bottom + 0.5; })
                .map((e) => e.id || e.textContent.trim());
              const open = '#rgroups [role=tabpanel]:not([hidden]) .rb-group';
              for (const g of document.querySelectorAll(open))
                if (g.getClientRects().length) tops.add(Math.round(g.getBoundingClientRect().top));
              return { stray, rows: tops.size };
            }"""
        )
        assert outside == {"stray": [], "rows": 1}, name
    height = float(css(p, "#tab-file", "height")[:-2])
    assert abs(height - (28 if theme == "glass" else 36)) < 1


def test_presenting_hides_the_ribbon(open_deck):
    p = open_edit(open_deck, DECK)
    p.keyboard.press("f")
    p.wait_for_function("document.querySelector('.deck-root').classList.contains('presenting')")
    assert p.is_hidden("#top")


def test_the_clipboard_group_copies_cuts_and_pastes_items(open_deck):
    p = open_edit(open_deck, DECK)
    select_item(p, ".slot[data-block=s]")
    tab(p, "home").click("[data-command='slides.copy']")
    p.click("[data-command='slides.paste']")
    p.wait_for_function("document.querySelectorAll('.slot[data-block]').length === 4")
    p.click("[data-command='slides.cut']")
    p.wait_for_function("document.querySelectorAll('.slot[data-block]').length === 3")
    p.click("[data-command='slides.paste']")
    p.wait_for_function("document.querySelectorAll('.slot[data-block]').length === 4")


def test_the_design_tab_opens_the_slide_background_panel(open_deck):
    p = tab(open_edit(open_deck, DECK), "design")
    p.click("[data-command='slides.background']")
    p.wait_for_selector("#fmt-panel", state="visible")


def test_the_animations_tab_opens_the_appear_menu_of_the_selection(open_deck):
    p = open_edit(open_deck, DECK)
    select_item(p, ".slot[data-block=s]")
    tab(p, "animations").click("[data-command='slides.appear']")
    p.wait_for_selector("#menu", state="visible")
    assert p.locator("#menu button:visible").count() > 0


def test_the_review_tab_opens_find_replace_comments_and_accessibility(open_deck):
    p = tab(open_edit(open_deck, DECK), "review")
    p.click("[data-command='slides.find']")
    p.wait_for_selector("#find", state="visible")
    assert p.is_hidden("#find-r")
    p.click("[data-command='slides.replace']")
    p.wait_for_selector("#find-r", state="visible")
    p.click("[data-command='slides.comments']")
    p.wait_for_selector("#comments", state="visible")
    p.click("[data-command='slides.a11y']")
    p.wait_for_selector("#a11y", state="visible")


def test_the_slide_show_tab_opens_the_presenter_window(open_deck):
    p = tab(open_edit(open_deck, DECK), "slideshow")
    with p.context.expect_page() as popup:
        p.click("[data-command='slides.presenter']")
    assert "window=slides.presenter" in popup.value.url


# the buttons of the strip and the groups that keep their label only: no shipped icon names them
NO_ICON = {"file", "autosave", "pill", "slides.section"}
STRIP = {"save-btn": "Save (", "undo-btn": "Undo (", "redo-btn": "Redo ("}


def icons_drawn(p):
    """Wait until the icon set has filled every icon of the ribbon."""
    p.wait_for_function(
        "() => document.querySelectorAll('#top [data-icon] > svg[data-name]').length"
        " === document.querySelectorAll('#top [data-icon]').length"
    )


def test_every_ribbon_and_strip_button_has_an_icon_or_is_in_the_label_only_list(open_deck):
    p = open_edit(open_deck, DECK)
    icons_drawn(p)
    bare = p.evaluate(
        "[...document.querySelectorAll('#qat button, #rgroups button')]"
        ".filter((b) => !b.querySelector('svg')).map((b) => b.id || b.dataset.command)"
    )
    assert set(bare) == NO_ICON


def test_save_undo_and_redo_are_square_icon_buttons_named_with_their_shortcuts(open_deck):
    p = open_edit(open_deck, DECK)
    icons_drawn(p)
    for button, shortcut in STRIP.items():
        assert p.evaluate(f"document.getElementById('{button}').textContent.trim()") == ""
        assert p.get_attribute(f"#{button}", "aria-label") == shortcut[:-2]
        assert p.get_attribute(f"#{button}", "title").startswith(shortcut)
        assert p.locator(f"#{button} svg").count() == 1


@pytest.mark.parametrize("theme", THEMES)
def test_the_strip_buttons_are_one_step_above_the_controls(open_deck, theme):
    p = open_deck(DECK, before=prefer(theme), **VIEW)
    p.wait_for_selector("#thumbs .th")
    strip = 32 if theme == "glass" else 40
    for button in ["save-btn", "undo-btn", "redo-btn", "present"]:
        assert round(float(css(p, f"#{button}", "height")[:-2])) == strip
    assert round(float(css(p, "#save-btn", "width")[:-2])) == strip


@pytest.mark.parametrize("theme", THEMES)
def test_ribbon_icons_share_one_size_and_the_strip_icons_are_one_step_larger(open_deck, theme):
    p = open_deck(DECK, before=prefer(theme), **VIEW)
    p.wait_for_selector("#thumbs .th")
    icons_drawn(p)
    widths = (
        "(sel) => [...document.querySelectorAll(sel)]"
        ".filter((s) => s.getBoundingClientRect().width > 0)"
        ".map((s) => Math.round(s.getBoundingClientRect().width * 10) / 10)"
    )
    ribbon = []
    for name in ["home", "insert", "design", "animations", "slideshow", "code", "review", "view"]:
        ribbon += tab(p, name).evaluate(widths, "#rgroups button > svg")
    strip = p.evaluate(widths, "#qat > :is(#save-btn, #undo-btn, #redo-btn) > svg")
    assert len(ribbon) > 20 and len(set(ribbon)) == 1, sorted(set(ribbon))  # no large first button
    assert len(strip) == 3 and len(set(strip)) == 1 and strip[0] > ribbon[0], (strip, ribbon[0])


def view_groups(p):
    """The View tab's visible groups as {name: (compact, [(visible word, accessible name)])}."""
    return p.evaluate(
        """() => Object.fromEntries([...document.querySelectorAll(
            '#rgroups [data-panel=view] .rb-group')].filter((g) => g.getClientRects().length)
          .map((g) => [g.getAttribute('aria-label'), [
            g.classList.contains('rb-compact'),
            [...g.querySelectorAll('button')].map((b) => [
              b.innerText.trim(), b.getAttribute('aria-label') || b.title])]]))"""
    )


def test_a_ribbon_tab_that_does_not_fit_drops_the_words_of_its_rightmost_group_first(open_deck):
    p = open_deck(
        DECK, before=prefer("expressive", "light"), viewport={"width": 1280, "height": 800}
    )
    p.wait_for_selector("#thumbs .th")
    tab(p, "view")
    groups = view_groups(p)
    assert groups["Panels"][0] is False and groups["Panels"][1][0][0] == "Slide panel"
    compact, buttons = groups["Canvas"]
    assert compact is True
    assert all(word == "" and name for word, name in buttons)  # icons only, names kept
    assert "Rulers" in [name for _, name in buttons]  # the word moved to the accessible name


def test_at_a_wide_bar_every_group_shows_its_words_and_a_resize_compacts_and_restores(open_deck):
    p = open_deck(
        DECK, before=prefer("expressive", "light"), viewport={"width": 1600, "height": 900}
    )
    p.wait_for_selector("#thumbs .th")
    tab(p, "view")
    assert not any(compact for compact, _ in view_groups(p).values())
    p.set_viewport_size({"width": 1280, "height": 800})
    p.wait_for_function("document.querySelector('#rgroups [data-panel=view] .rb-group.rb-compact')")
    assert view_groups(p)["Canvas"][0] is True
    p.set_viewport_size({"width": 1600, "height": 900})
    p.wait_for_function(
        "!document.querySelector('#rgroups [data-panel=view] .rb-group.rb-compact')"
    )
