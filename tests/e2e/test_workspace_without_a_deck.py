"""Workspaces whose open documents are not a deck first: the host and the deck still work.

A workspace that opens no document is a working host (code tabs, the terminal dock); the deck opens
the first open document the slides plugin claims, whatever comes before it.
"""

import json
import os

from helpers import VIEW, open_rig_page

EDITOR = "#editor-area .ed-pane:not([hidden]) .cm-content"


def workspace(rig, open_documents, deck=True):
    """A workspace with tool.py whose manifest opens `open_documents`; no deck: no talk.md."""
    folder = rig.workspace()
    manifest_path = os.path.join(folder, ".skyde", "workspace.json")
    with open(manifest_path, encoding="utf-8") as f:
        manifest = json.load(f)
    manifest["open"] = open_documents
    manifest.pop("deck", None)
    with open(manifest_path, "w", encoding="utf-8") as f:
        json.dump(manifest, f)
    if deck:
        rig.world.plant("talk/talk.md", "# The claimed deck\n")
    else:
        os.remove(os.path.join(folder, "talk.md"))
    rig.world.plant("talk/tool.py", "def f(x):\n    return x + 1\n")
    rig.post("/api/workspace/open", {"path": folder})
    return folder


def test_a_workspace_with_no_deck_lists_its_files_and_opens_a_code_file(browser, rig):
    workspace(rig, [], deck=False)
    page = browser.new_page(**VIEW)
    page.errors = []
    page.on("pageerror", lambda e: page.errors.append(str(e)))
    open_rig_page(page, rig)
    page.click("#ibar [data-view=explorer]")
    page.click("#ftree .kids[data-root=workspace] .ff:text-is('tool.py')")
    page.wait_for_selector(EDITOR)
    assert "return x + 1" in page.inner_text(EDITOR)
    page.keyboard.press("Escape")
    page.keyboard.press("t")
    page.wait_for_selector("#dock .xterm")
    assert page.errors == []
    page.close()


def test_the_deck_opens_the_first_open_document_the_slides_plugin_claims(browser, rig):
    workspace(rig, ["tool.py", "talk.md"])
    page = browser.new_page(**VIEW)
    page.errors = []
    page.on("pageerror", lambda e: page.errors.append(str(e)))
    open_rig_page(page, rig)
    page.wait_for_selector("#stage .slide h1:text-is('The claimed deck')", state="attached")
    assert page.errors == []
    page.close()
