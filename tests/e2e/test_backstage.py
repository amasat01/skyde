"""The File backstage: a full-page list of pages over the editor, left with Esc or the arrow."""

import pytest
from helpers import EDITOR_DECK, VIEW, prefer, ready, tab

PAGES = [
    "workspace",
    "settings",
    "slides.new",
    "slides.open",
    "slides.export",
    "slides.share",
]  # those of a plain deck
# what each page holds: the ids that moved here from the dialog, the panel and the gear's popover
PAGE_IDS = {
    "slides.new": ["new-name", "new-go"],
    "slides.open": ["open-list"],
    "workspace": [
        "ws-path",
        "ws-new",
        "ws-open",
        "bundle-path",
        "bundle-open",
        "bs-make-workspace",
    ],
    "slides.export": ["bs-formats"],
    "slides.share": ["bs-share-modes"],
    "settings": ["ap-theme", "ap-mode"],
}


def entry(page_name):
    """The backstage list entry of page `page_name`."""
    return f'#bs-nav [data-page="{page_name}"]'


@pytest.fixture
def backstage(open_deck):
    """The editor with the backstage open on the page File opens on a deck."""
    p = ready(open_deck(EDITOR_DECK, **VIEW))
    p.click("#tab-file")
    p.wait_for_selector("#backstage", state="visible")
    return p


def shows_its_controls(p, name):
    """Open page `name` and check that it alone is shown, with each of its controls.

    A control filled from a host answer (the Open page's deck list is empty, so zero-sized, until
    the deck list arrives) is waited for, not sampled once.
    """
    p.click(entry(name))
    assert p.get_attribute(entry(name), "aria-selected") == "true"
    assert p.locator("#bs-body > section:visible").count() == 1
    for control in PAGE_IDS[name]:
        p.wait_for_selector(f"#{control}", state="visible")


@pytest.mark.parametrize("name", PAGES)
def test_each_page_shows_its_controls_and_only_its_own(backstage, name):
    shows_its_controls(backstage, name)


# the page's fetch answers the deck list a second late, after the Open page is already shown
SLOW_DECK_LIST = """
const fetchNow = window.fetch;
window.fetch = (url, init) =>
  String(url).includes("/plugins/slides/api/decks")
    ? new Promise((answer) => setTimeout(() => answer(fetchNow(url, init)), 1000))
    : fetchNow(url, init);
"""


def test_the_open_page_shows_its_deck_list_when_the_list_answers_after_the_page_opened(open_deck):
    p = ready(open_deck(EDITOR_DECK, before=lambda pg: pg.add_init_script(SLOW_DECK_LIST), **VIEW))
    p.click("#tab-file")
    p.wait_for_selector("#backstage", state="visible")
    shows_its_controls(p, "slides.open")


def test_file_on_a_deck_opens_on_the_slides_open_page(backstage):
    assert backstage.get_attribute(entry("slides.open"), "aria-selected") == "true"


def test_a_plain_deck_lists_no_versions_pages(backstage):
    assert backstage.is_hidden(entry("save-version")) and backstage.is_hidden(entry("versions"))


@pytest.mark.parametrize("leave", ["Escape", "#bs-back"])
def test_escape_and_the_arrow_return_with_focus_on_the_file_tab(backstage, leave):
    if leave == "Escape":
        backstage.keyboard.press("Escape")
    else:
        backstage.click(leave)
    backstage.wait_for_selector("#backstage", state="hidden")
    assert backstage.evaluate("document.activeElement.id") == "tab-file"
    assert backstage.evaluate("document.getElementById('top').inert") is False


def test_the_editor_behind_the_backstage_takes_no_input(backstage):
    assert backstage.evaluate("document.getElementById('top').inert") is True
    assert backstage.evaluate("document.getElementById('work').inert") is True


def test_the_panel_menu_and_the_open_dialog_are_gone(backstage):
    assert backstage.locator("#pmenu, #opend").count() == 0


def test_the_gear_opens_the_settings_page_and_the_look_changes_from_there(open_deck):
    p = ready(open_deck(EDITOR_DECK, before=prefer("glass", "light"), **VIEW))
    p.click("#appearance-btn")
    p.wait_for_selector("#ap-theme", state="visible")
    assert p.get_attribute(entry("settings"), "aria-selected") == "true"
    p.select_option("#ap-theme", "expressive")
    p.wait_for_function("document.documentElement.dataset.theme === 'expressive'")


def test_the_export_page_draws_the_current_slide_and_lists_every_plain_format(backstage):
    backstage.click(entry("slides.export"))
    backstage.wait_for_selector("#bs-preview img", state="visible")
    assert backstage.locator("#bs-formats li:visible").count() == 7
    assert backstage.locator("#bs-formats [data-workspace]:visible").count() == 0


def test_the_slide_show_tab_export_button_opens_the_export_page(open_deck):
    p = tab(ready(open_deck(EDITOR_DECK, **VIEW)), "slideshow")
    p.click("[data-command='slides.export']")
    p.wait_for_selector("#bs-formats", state="visible")


def test_the_share_page_starts_a_share_without_presenting(backstage):
    backstage.click(entry("slides.share"))
    backstage.click("#bs-share-modes [data-share=remote]")
    backstage.wait_for_function(
        "document.querySelector('.deck-root').classList.contains('sharing')"
    )
    assert backstage.requested("share_start") and not backstage.evaluate(
        "document.querySelector('.deck-root').classList.contains('presenting')"
    )
