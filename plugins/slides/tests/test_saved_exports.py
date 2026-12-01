"""Where a saved export went: the page names the place and offers Finder.

A browser tab saves a download in the browser's own folder and names the file; the app window
asks with its save panel and then tells the page the path (the `skyde-saved` event), which the page
names with a Show in Finder action. The panel and Finder belong to the window and are checked
there; these tests cover the page's side.
"""

import json

from helpers import VIEW, export_row

DECK = "# One\n\nSome text\n"

# what the app window's injected script sets before the page runs
APP_WINDOW = "window.skydeAppWindow = true;"


def toast_text(p):
    """The text of the toast bar while it is shown."""
    p.wait_for_selector("#toast.on")
    return p.text_content("#toast")


def test_a_browser_download_names_the_file_and_the_browsers_folder(open_deck):
    p = open_deck(DECK, **VIEW)
    with p.expect_download() as download:
        export_row(p, "pptx")
    assert download.value.suggested_filename == "talk.pptx"
    assert "Downloaded talk.pptx to the browser's downloads folder" in toast_text(p)


def test_in_the_app_window_a_download_leaves_naming_the_place_to_the_window(open_deck):
    p = open_deck(DECK, before=lambda pg: pg.add_init_script(APP_WINDOW), **VIEW)
    with p.expect_download():
        export_row(p, "pptx")
    # the browser-tab message is shown in the same task as the click that starts the download
    assert "Downloaded" not in (p.text_content("#toast") or "")


def test_a_saved_export_names_its_path_and_shows_it_in_finder(open_deck):
    p = open_deck(DECK, **VIEW)
    p.route("**/api/app/reveal*", lambda route: route.fulfill(status=204))
    p.evaluate(
        "window.dispatchEvent(new CustomEvent('skyde-saved', "
        "{ detail: { path: '/Users/me/Talks/talk.pptx' } }))"
    )
    assert "Saved to /Users/me/Talks/talk.pptx" in toast_text(p)
    with p.expect_request("**/api/app/reveal*") as request:
        p.click("#toast button:text('Show in Finder')")
    assert request.value.method == "POST"
    assert json.loads(request.value.post_data or "{}") == {"path": "/Users/me/Talks/talk.pptx"}


def test_an_export_the_window_could_not_save_is_an_error_naming_the_file(open_deck):
    p = open_deck(DECK, **VIEW)
    reason = "/Users/me/Talks/talk.pptx could not be saved: the download failed"
    p.evaluate(
        "r => window.dispatchEvent(new CustomEvent('skyde-save-failed', { detail: { error: r } }))",
        reason,
    )
    assert reason in toast_text(p)
    assert p.get_attribute("#toast", "role") == "alert"  # an error stays until closed
