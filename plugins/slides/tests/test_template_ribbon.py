"""Design > Template and File > New with a template: the choice, the key it writes, the trust."""

import json
import os

from helpers import THEME, VIEW, WEB, click_item, open_rig_page, tab, until
from test_theme import UNT

MANIFEST = os.path.join(".skyde", "workspace.json")  # the workspace's own file (docs/PROTOCOL.md)

TEMPLATE = "[data-command='slides.template']"
ACCENT = "getComputedStyle(document.querySelector('#stage')).getPropertyValue('--accent').trim()"


def deck_folder(rig):
    return rig.dir.name


def put(path, text="x"):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as f:
        f.write(text)


def new_page(p):
    """Open File > New."""
    p.click("#file")
    p.click('#bs-nav [data-page="slides.new"]')


def choose_new_template(p, name):
    """Pick the listed template `name` on the New page."""
    p.wait_for_selector(f"#new-template option[value='{name}']", state="attached")
    p.select_option("#new-template", name)


def test_the_template_gallery_lists_a_template_file_of_the_decks_folder(open_deck, rig):
    put(deck_folder(rig) + "/house.pptx")
    put(deck_folder(rig) + "/agency.potx")  # a PowerPoint template file themes as a deck does
    p = open_deck("# One\n", **VIEW)
    tab(p, "design").click(TEMPLATE)
    p.wait_for_selector("#menu button:visible")
    labels = p.locator("#menu button:visible").all_inner_texts()
    assert [t.strip() for t in labels][0] == "None" and any("house.pptx" in t for t in labels)
    assert any("agency.potx" in t for t in labels)
    assert any("Path or web address" in t for t in labels)
    assert p.get_attribute(TEMPLATE, "aria-haspopup") == "menu" and p.errors == []


def test_choosing_a_template_writes_the_key_and_applies_the_theme_and_none_removes_it(
    open_deck, rig
):
    put(deck_folder(rig) + "/house.pptx")
    p = open_deck("# One\n", **VIEW)
    rig.themes = {"house.pptx": THEME}
    tab(p, "design").click(TEMPLATE)
    click_item(p, "house.pptx")
    p.wait_for_function(f"{ACCENT} === '#E4572E'")
    p.keyboard.press("ControlOrMeta+s")
    until(lambda: rig.saved)
    assert rig.saved[-1]["text"].startswith("---\ntemplate: house.pptx\n---\n# One")
    p.keyboard.press("ControlOrMeta+z")  # one undo step takes the whole choice back
    p.wait_for_function(f"{ACCENT} !== '#E4572E'")
    p.keyboard.press("ControlOrMeta+Shift+z")
    p.wait_for_function(f"{ACCENT} === '#E4572E'")
    tab(p, "design").click(TEMPLATE)
    click_item(p, "None")
    p.wait_for_function(f"{ACCENT} !== '#E4572E'")
    p.keyboard.press("ControlOrMeta+s")
    until(lambda: "template" not in rig.saved[-1]["text"])
    assert p.errors == []


# the accent of slide `i`'s thumbnail, read inside its shadow root (kept on the frame as `root`)
THUMB_ACCENT = """(i) => getComputedStyle(
  document.querySelectorAll('#thumbs .th')[i].firstChild.root.querySelector('.pv-frame')
).getPropertyValue('--accent').trim()"""


def test_a_template_choice_redraws_every_thumbnail_in_the_new_theme(open_deck, rig):
    put(deck_folder(rig) + "/house.pptx")
    p = open_deck("# One\n\n---\n\n# Two\n", **VIEW)
    p.wait_for_selector("#thumbs .th >> nth=1")
    before = p.evaluate(THUMB_ACCENT, 1)
    rig.themes = {"house.pptx": THEME}
    tab(p, "design").click(TEMPLATE)
    click_item(p, "house.pptx")
    p.wait_for_function(f"{ACCENT} === '#E4572E'")
    # slide 2 is not the current one: its thumbnail is redrawn for the theme, not for its text
    p.wait_for_function(f"({THUMB_ACCENT})(1) === '#E4572E'")
    assert before != "#E4572E" and p.errors == []


def test_a_template_that_runs_code_asks_for_trust_before_anything_is_built(open_deck, rig):
    os.makedirs(deck_folder(rig) + "/docs")
    put(deck_folder(rig) + "/docs/conf.py", "project = 'P'\n")
    p = open_deck("# One\n", **VIEW)
    rig.themes, rig.untrusted = {"docs": WEB}, UNT
    tab(p, "design").click(TEMPLATE)
    click_item(p, "docs")
    p.wait_for_selector("dialog.ptrust[open]")
    assert rig.trusted == []  # the question comes before any build
    p.click("dialog.ptrust [data-trust=yes]")
    p.wait_for_function(
        "getComputedStyle(document.querySelector('#stage')).getPropertyValue('--header-bg')"
        ".trim() === '#123456'"
    )
    assert rig.trusted[0]["template"] == "docs" and p.errors == []


def test_new_outside_a_workspace_creates_and_opens_the_deck_with_the_chosen_template(
    open_deck, rig
):
    put(deck_folder(rig) + "/house.pptx")
    p = open_deck("# One\n", **VIEW)
    rig.themes = {"house.pptx": THEME}
    new_page(p)
    choose_new_template(p, "house.pptx")
    p.fill("#new-name", "fresh")
    p.click("#new-go")
    p.wait_for_function("document.querySelector('#file')?.textContent === 'fresh.md'")
    with open(deck_folder(rig) + "/fresh.md") as f:
        assert f.read() == "---\ntemplate: house.pptx\n---\n# fresh\n"
    p.wait_for_function(f"{ACCENT} === '#E4572E'")
    assert p.errors == []


def test_a_new_deck_whose_theme_is_slow_keeps_its_own_text_and_template(open_deck, rig):
    # typing the name arms the page's 100 ms typing timer; a slow theme keeps the new deck
    # loading past it, so the timer fires while the previous deck is still on the stage
    put(deck_folder(rig) + "/house.pptx")
    p = open_deck("# One\n", **VIEW)
    rig.themes = {"house.pptx": THEME}
    rig.theme_seconds = 0.6
    new_page(p)
    choose_new_template(p, "house.pptx")
    p.fill("#new-name", "fresh")
    p.click("#new-go")
    p.wait_for_function(f"{ACCENT} === '#E4572E'")
    p.wait_for_function("document.querySelector('.slide h1')?.textContent === 'fresh'")
    with open(deck_folder(rig) + "/fresh.md") as f:
        assert f.read() == "---\ntemplate: house.pptx\n---\n# fresh\n"
    assert [call.get("template") for call in rig.theme_calls] == ["house.pptx"]
    assert p.errors == []


def test_new_refuses_an_existing_name_by_name(open_deck, rig):
    put(deck_folder(rig) + "/fresh.md", "# Mine\n")
    p = open_deck("# One\n", **VIEW)
    new_page(p)
    p.fill("#new-name", "fresh")
    p.click("#new-go")
    p.wait_for_function(
        "document.querySelector('#toast')?.textContent.includes('fresh.md already')"
    )
    with open(deck_folder(rig) + "/fresh.md") as f:
        assert f.read() == "# Mine\n"


def test_new_inside_a_workspace_creates_the_deck_there_and_adds_it_to_open(browser, rig):
    folder = rig.workspace()
    put(folder + "/house.pptx")
    p = browser.new_page(**VIEW)
    p.add_init_script("localStorage.setItem('skyde.plugin.slides.noshareask', '1')")
    p.errors = []
    p.on("pageerror", lambda e: p.errors.append(str(e)))
    open_rig_page(p, rig)
    new_page(p)
    assert p.is_visible("#new-go")  # a workspace no longer hides New
    choose_new_template(p, "house.pptx")
    p.fill("#new-name", "fresh")
    p.click("#new-go")
    p.wait_for_function("document.querySelector('#file')?.textContent === 'fresh.md'")
    with open(os.path.join(folder, MANIFEST), encoding="utf-8") as f:
        assert "fresh.md" in json.load(f)["open"]
    with open(folder + "/fresh.md") as f:
        assert f.read() == "---\ntemplate: house.pptx\n---\n# fresh\n"
    assert p.errors == []
    p.close()


def test_browse_asks_for_a_path_or_address_and_writes_it_as_the_template(open_deck, rig):
    p = open_deck("# One\n", **VIEW)
    rig.themes = {"https://example.org/theme": THEME}  # the real loader would fetch it
    tab(p, "design").click(TEMPLATE)
    click_item(p, "Path or web address")
    p.fill("#ask-in", "https://example.org/theme")
    p.keyboard.press("Enter")
    p.wait_for_function(f"{ACCENT} === '#E4572E'")
    p.keyboard.press("ControlOrMeta+s")
    until(lambda: rig.saved)
    assert rig.saved[-1]["text"].startswith("---\ntemplate: https://example.org/theme\n---\n")


def test_choosing_the_template_the_deck_has_builds_it_again(open_deck, rig):
    site = "https://example.org/theme"
    rig.themes = {site: THEME}
    p = open_deck(f"---\ntemplate: {site}\n---\n# One\n", **VIEW)
    p.wait_for_function(f"{ACCENT} === '#E4572E'")
    built = len(rig.theme_calls)
    tab(p, "design").click(TEMPLATE)
    click_item(p, "Path or web address")
    p.fill("#ask-in", site)
    p.keyboard.press("Enter")
    until(lambda: len(rig.theme_calls) == built + 1)  # one more build of the same template


def app_window(chosen, asked):
    """Play the app window: its flag, and a Finder panel that answers `chosen`.

    Each panel request's body is recorded in `asked`; the window's other routes answer nothing.
    """

    def finder(route):
        asked.append(json.loads(route.request.post_data))
        route.fulfill(json={"path": chosen})

    def before(pg):
        pg.add_init_script("window.skydeAppWindow = true;")
        pg.route("**/api/app/pick*", finder)
        for chrome_route in ("menu", "icon", "log", "fonts"):
            pg.route(f"**/api/app/{chrome_route}*", lambda r: r.fulfill(status=204))

    return before


def show_page(p, name):
    """Show the File page `name`, as the app window's File menu does."""
    p.evaluate(
        "n => document.dispatchEvent(new CustomEvent('skyde-app-menu', "
        "{ detail: { action: 'page', name: n } }))",
        name,
    )


def test_in_the_app_window_browse_writes_the_template_finder_chose(open_deck, rig):
    chosen, asked = deck_folder(rig) + "/house.pptx", []
    put(chosen)
    p = open_deck("# One\n", before=app_window(chosen, asked), **VIEW)
    tab(p, "design").click(TEMPLATE)
    click_item(p, "Browse")
    until(lambda: asked)
    assert asked == [
        {"kind": "file", "title": "Choose a PowerPoint template", "extensions": ["pptx", "potx"]}
    ]
    p.wait_for_selector("#dirty", state="visible")  # the choice is an edit of the deck
    p.keyboard.press("ControlOrMeta+s")
    until(lambda: rig.saved)
    assert rig.saved[-1]["text"].startswith(f"---\ntemplate: {chosen}\n---\n")


def test_in_the_app_window_the_new_pages_last_template_entry_asks_finder(open_deck, rig):
    chosen, asked = deck_folder(rig) + "/house.pptx", []
    put(chosen)
    p = open_deck("# One\n", before=app_window(chosen, asked), **VIEW)
    show_page(p, "slides.new")
    p.wait_for_selector("#new-template option", state="attached")
    p.select_option("#new-template", index=p.locator("#new-template option").count() - 1)
    p.wait_for_function(f"document.querySelector('#new-template-other').value === {chosen!r}")
    assert [a["extensions"] for a in asked] == [["pptx", "potx"]]


def test_in_the_app_window_the_open_page_opens_the_deck_finder_chose(open_deck, rig):
    chosen, asked = deck_folder(rig) + "/elsewhere.md", []
    put(chosen, "# Chosen in Finder\n")
    p = open_deck("# One\n", before=app_window(chosen, asked), **VIEW)
    show_page(p, "slides.open")
    p.click("#open-browse")
    p.wait_for_function("document.querySelector('#stage')?.textContent.includes('in Finder')")
    assert asked == [{"kind": "file", "title": "Open a deck", "extensions": ["md"]}]


def test_a_browser_tab_offers_no_finder_on_the_open_page(open_deck):
    p = open_deck("# One\n", **VIEW)
    p.click("#file")
    p.wait_for_selector("#bs-open", state="visible")
    assert p.locator("#open-browse").is_hidden()
