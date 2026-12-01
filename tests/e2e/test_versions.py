"""A workspace deck in the page.

It covers the Versions tab, Save version, the automatic version before presenting, the kernel
folder choice and creating a workspace from the Open dialog.
"""

import os
import subprocess

from helpers import VIEW, put, until

TAB = '#bs-nav [data-page="versions"]'  # the backstage entries that exist only in a workspace
SAVE = '#bs-nav [data-page="save-version"]'


def git(folder, *args):
    """Run git in `folder` as an independent oracle of what the app committed."""
    return subprocess.run(
        ["git", "-C", str(folder), *args], capture_output=True, text=True, check=True
    ).stdout


def names(page):
    return page.locator("#ver-list .ver-row span").all_inner_texts()


def test_versions_tab_saves_opens_and_restores_a_version(workspace_page):
    page, folder, _ = workspace_page
    page.click("#tab-file")
    assert page.is_visible(TAB) and page.is_visible(SAVE)
    page.click(TAB)
    page.wait_for_selector("#ver-list .ver-row")
    assert names(page) == ["Create the workspace"]
    put(f"{folder}/talk.md", "# Changed\n")  # an outside edit: the page adopts it
    page.wait_for_function("document.querySelector('#stage').textContent.includes('Changed')")
    page.click(SAVE)
    page.fill("#ver-name", "second")
    page.keyboard.press("ControlOrMeta+Shift+S")  # the shortcut works from a text field
    page.wait_for_selector("#toast:has-text('Version saved')")
    assert page.input_value("#ver-name") == ""
    page.click(TAB)
    page.wait_for_function("document.querySelectorAll('#ver-list .ver-row').length === 2")
    assert names(page) == ["second", "Create the workspace"]
    assert git(folder, "show", "HEAD:talk.md") == "# Changed\n"
    page.click("#ver-list .ver-row:last-child button:has-text('Open')")  # read-only view
    page.wait_for_selector("#ver-view:not([hidden])")
    assert page.inner_text("#ver-text") == "# talk\n" and page.inner_text("#ver-title") == (
        "Create the workspace"
    )
    page.click("#ver-restore")
    page.wait_for_function("document.querySelector('#stage').textContent.includes('talk')")
    with open(f"{folder}/talk.md") as f:
        assert f.read() == "# talk\n"
    page.wait_for_function("document.querySelectorAll('#ver-list .ver-row').length === 3")
    assert names(page)[0].startswith("Restore ")
    page.click(SAVE)
    page.click("#ver-save")
    page.wait_for_selector("#toast:has-text('Nothing changed')")
    assert page.errors == []


def test_saving_a_version_writes_the_unsaved_edit_first(workspace_page):
    page, folder, _ = workspace_page
    page.click("#autosave")  # autosave off: the edit stays unsaved
    page.dblclick("#stage .slide h1")
    page.fill("textarea.inline", "edited")
    page.keyboard.press("Escape")
    page.wait_for_selector("#dirty:not([hidden])")
    page.keyboard.press("ControlOrMeta+Shift+S")
    page.wait_for_selector("#toast:has-text('Version saved')")
    assert "edited" in git(folder, "show", "HEAD:talk.md")
    assert page.errors == []


def test_presenting_saves_a_dirty_workspace_as_a_version_in_the_background(workspace_page):
    page, folder, _ = workspace_page
    put(f"{folder}/scripts/helper.py", "X = 1\n")
    page.keyboard.press("F5")
    page.wait_for_function("document.querySelector('.deck-root').classList.contains('presenting')")
    until(
        lambda: (
            git(folder, "log", "-1", "--format=%s").strip() == "Automatic version before presenting"
        )
    )
    assert page.errors == []


def test_the_kernel_folder_choice_is_a_workspace_setting(workspace_page):
    page, folder, rig = workspace_page
    page.click("#pill")
    assert page.is_visible("#kcwd") and page.input_value("#kcwd") == "target"
    page.select_option("#kcwd", "workspace")
    until(lambda: {"op": "set_kernel_cwd", "cwd": "workspace"} in rig.ops)
    assert page.input_value("#kcwd") == "workspace" and page.errors == []


def test_a_plain_deck_has_no_versions(open_deck):
    page = open_deck("# One\n", **VIEW)
    page.click("#tab-file")
    assert page.is_hidden(TAB) and page.is_hidden(SAVE)
    page.keyboard.press("Escape")
    page.click("#pill")
    assert page.is_hidden("#kcwd")
    page.keyboard.press("ControlOrMeta+Shift+S")
    page.wait_for_selector("#toast:has-text('needs a workspace')")
    assert page.errors == []


def test_creating_a_workspace_from_the_open_dialog(open_deck, tmp_path):
    page = open_deck("# One\n", **VIEW)
    folder = tmp_path / "fresh talk"
    page.click("#file")
    page.click('#bs-nav [data-page="workspace"]')
    page.fill("#ws-path", str(folder))
    page.click("#ws-new")
    page.wait_for_function("document.querySelector('#file')?.textContent === 'fresh talk.md'")
    page.wait_for_selector(TAB, state="attached")
    assert os.path.isfile(folder / ".skyde" / "workspace.json")
    assert git(folder, "log", "--format=%s").splitlines() == ["Create the workspace"]
    page.click("#file")
    assert page.is_hidden("#open-list")
    page.click('#bs-nav [data-page="workspace"]')
    page.fill("#ws-path", str(tmp_path / "missing"))
    page.click("#ws-open")
    page.wait_for_selector("#toast:has-text('is not a workspace')")
    assert page.errors == []


def test_the_versions_view_and_the_versions_page_are_one_element(workspace_page):
    page, _, _ = workspace_page
    page.click("#ibar [data-view=versions]")
    page.wait_for_selector("#v-versions #versions .ver-row")
    assert names(page) == ["Create the workspace"]
    page.click("#tab-file")
    page.click(TAB)
    assert page.is_visible("#bs-body #versions .ver-row") and page.locator("#versions").count() == 1
    page.keyboard.press("Escape")
    page.wait_for_selector("#v-versions #versions .ver-row")
    assert page.is_visible("#versions") and page.errors == []


def test_a_version_is_saved_from_the_versions_view(workspace_page):
    page, folder, _ = workspace_page
    page.click("#ibar [data-view=versions]")
    put(f"{folder}/talk.md", "# Edited\n")
    page.wait_for_function("document.querySelector('#stage').textContent.includes('Edited')")
    page.fill("#v-versions #ver-name", "from the view")
    page.click("#v-versions #ver-save")
    until(lambda: names(page)[:1] == ["from the view"])
    assert page.errors == []
