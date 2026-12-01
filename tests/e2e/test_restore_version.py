"""File > Restore previous version: the versions the host keeps of the file in front."""

import os
import pathlib

from helpers import until

PAGE = '#bs-nav [data-page="restore"]'
ROWS = "#rs-list .ver-row"
# save `text` as the deck's document does: one edit, then the save through the host
SAVE_TEXT = """async (text) => {
  const store = await import('/docstore.js');
  const doc = await store.held({ root: 'workspace', path: 'talk.md' });
  doc.edit(() => doc.codec.parse(text), 'test');
  await doc.save();
  doc.close();
}"""


def kept(folder):
    """The texts under .versions/talk.md, oldest first: the oracle on disk."""
    directory = f"{folder}/.versions/talk.md"
    names = sorted(os.listdir(directory)) if os.path.isdir(directory) else []
    return [pathlib.Path(f"{directory}/{n}").read_text() for n in names]


def disk(folder):
    """The deck file as it is on disk."""
    return pathlib.Path(f"{folder}/talk.md").read_text()


def save(page, text):
    page.evaluate(SAVE_TEXT, text)


def open_page(page):
    page.click("#tab-file")
    page.click(PAGE)


def stage_has(page, word):
    page.wait_for_function(
        "(w) => document.querySelector('#stage').textContent.includes(w)", arg=word
    )


def test_restoring_an_older_deck_is_one_undoable_edit_and_the_next_save_keeps_the_replaced(
    workspace_page,
):
    page, folder, _ = workspace_page
    save(page, "# First\n")
    save(page, "# Second\n")
    until(lambda: kept(folder) == ["# talk\n", "# First\n"])
    open_page(page)
    page.wait_for_function("document.querySelectorAll('#rs-list .ver-row').length === 2")
    previews = page.locator(f"{ROWS} span").all_inner_texts()
    assert previews == ["# First", "# talk"]  # newest first
    page.click(f"{ROWS}:last-child button")
    page.wait_for_selector("#backstage", state="hidden")
    stage_has(page, "talk")
    assert disk(folder) == "# Second\n"  # the file is not written behind
    page.keyboard.press("ControlOrMeta+z")
    stage_has(page, "Second")
    page.keyboard.press("ControlOrMeta+Shift+z")
    stage_has(page, "talk")
    save(page, "# talk\n")  # the saved text of the restored document
    until(lambda: disk(folder) == "# talk\n")
    assert kept(folder) == ["# talk\n", "# First\n", "# Second\n"]
    assert page.errors == []


def test_an_empty_save_over_the_deck_leaves_the_old_text_restorable(workspace_page):
    page, folder, _ = workspace_page
    save(page, "# Keep me\n")
    save(page, "")
    until(lambda: disk(folder) == "")
    open_page(page)
    page.wait_for_selector(ROWS)
    assert page.locator(f"{ROWS} span").first.inner_text() == "# Keep me"
    page.click(f"{ROWS}:first-child button")
    stage_has(page, "Keep me")
    assert page.errors == []


def test_a_code_tab_restores_its_own_file_as_one_undoable_edit(workspace_page):
    page, folder, _ = workspace_page
    pathlib.Path(f"{folder}/notes.md").write_text("one\n")
    page.click("#ibar [data-view=explorer]")
    page.click("#ftree .kids[data-root=workspace] .ff:text-is('notes.md')")
    editor = "#editor-area .ed-pane:not([hidden]) .cm-content"
    page.click(editor)
    for word in ("two", "three"):
        page.keyboard.press("ControlOrMeta+a")
        page.keyboard.type(word)
        page.keyboard.press("ControlOrMeta+s")
        until(lambda w=word: pathlib.Path(f"{folder}/notes.md").read_text() == w)
    # the editor joins edits less than half a second apart into one undo step: wait it out, as a
    # user opening the File page does
    page.wait_for_timeout(700)
    open_page(page)
    page.wait_for_function("document.querySelectorAll('#rs-list .ver-row').length === 2")
    assert page.locator(f"{ROWS} span").all_inner_texts() == ["two", "one"]
    page.click(f"{ROWS}:last-child button")
    page.wait_for_selector("#backstage", state="hidden")
    assert page.inner_text(editor).strip() == "one"
    page.keyboard.press("ControlOrMeta+z")
    assert page.inner_text(editor).strip() == "three"
    assert page.errors == []
