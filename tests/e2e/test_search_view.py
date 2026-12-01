"""The Search view: deck and file results in both roots, and the clicks that land."""

import os

from helpers import at_home, put, until

DECK = """# Needle title
Plain body

---
# Second
```{code-cell} python
print("needle in code")
```
<!-- a needle in the notes -->
"""
EDITOR = "#editor-area .ed-pane:not([hidden]) .cm-content"
DROP = """([sel, names]) => {
  const dt = new DataTransfer(); for (const n of names) dt.items.add(new File([n + "-data"], n));
  document.querySelector(sel).dispatchEvent(new DragEvent("drop", { dataTransfer: dt,
    bubbles: true, cancelable: true })); }"""


def search(p, query):
    p.click("#ibar [data-view=search]")
    p.fill("#sr-q", query)
    p.keyboard.press("Enter")


def hits(p, root_order):
    rows = p.locator(f'#sr-results [data-order="{root_order}"] .sr-hit').all_inner_texts()
    return [r.replace("\n", " ") for r in rows]


def test_search_finds_slide_text_notes_and_code_and_a_click_goes_to_the_slide(workspace_page):
    page, folder, _ = workspace_page
    put(f"{folder}/talk.md", DECK)
    page.wait_for_function("document.querySelector('#stage').textContent.includes('Needle')")
    search(page, "needle")
    page.wait_for_selector('#sr-results [data-order="0"] .sr-hit')
    texts = hits(page, 0)
    assert any("Needle title" in t for t in texts)
    assert any("needle in code" in t for t in texts) and any(
        "needle in the notes" in t for t in texts
    )
    assert page.locator('#sr-results [data-order="0"] h3').all_inner_texts() == [
        "Slide 1: Needle title (1)",
        "Slide 2: Second (2)",
    ]
    page.click('#sr-results [data-order="0"] .sr-hit:has-text("in code")')
    until(lambda: page.inner_text("#pos") == "2/2")


def test_search_finds_a_file_line_in_each_root_and_a_click_opens_it_at_the_line(workspace_page):
    page, folder, rig = workspace_page
    put(f"{folder}/helper.py", "a = 1\nb = 2\nneedle = 3\n")
    rig.world.plant("remote.py", "x = 1\nneedle on the host\n")
    rig.connect(at_home(rig))
    search(page, "needle")
    page.wait_for_selector('#sr-results [data-order="1"] .sr-hit')
    page.wait_for_selector('#sr-results [data-order="2"] .sr-hit')
    assert hits(page, 1) == ["3 needle = 3"] and hits(page, 2) == [
        "2 needle on the host",
        "3 needle = 3",
    ]
    page.click('#sr-results [data-order="1"] .sr-hit')
    page.wait_for_selector(EDITOR)
    assert page.inner_text("#ed-tabs .ed-tab[aria-selected=true]") == "helper.py"
    until(lambda: "needle = 3" in page.inner_text("#editor-area .cm-activeLine"))
    page.click('#sr-results [data-order="2"] .sr-hit')
    until(lambda: page.inner_text("#ed-tabs .ed-tab[aria-selected=true]") == "remote.py")
    assert page.errors == []


def test_a_slide_hit_leaves_the_editor_tab_for_the_deck(workspace_page):
    page, folder, _ = workspace_page
    put(f"{folder}/talk.md", DECK)
    put(f"{folder}/helper.py", "a = 1\n")
    page.wait_for_function("document.querySelector('#stage').textContent.includes('Needle')")
    page.click("#ibar [data-view=explorer]")
    page.click("#ftree .kids[data-root=workspace] .ff:text-is('helper.py')")
    page.wait_for_selector(EDITOR)
    search(page, "needle")
    page.click('#sr-results [data-order="0"] .sr-hit:has-text("in code")')
    until(lambda: page.is_hidden("#editor-area") and page.inner_text("#pos") == "2/2")


def test_the_case_toggle_narrows_the_query(workspace_page):
    page, folder, _ = workspace_page
    put(f"{folder}/talk.md", DECK)
    page.wait_for_function("document.querySelector('#stage').textContent.includes('Needle')")
    search(page, "Needle")
    page.wait_for_selector('#sr-results [data-order="0"] .sr-hit')
    n = len(hits(page, 0))
    page.click("#sr-case")
    until(lambda: len(hits(page, 0)) < n)
    assert page.get_attribute("#sr-case", "aria-pressed") == "true"


def test_a_drop_on_the_workspace_root_uploads_into_the_workspace_folder(workspace_page):
    page, folder, rig = workspace_page
    page.click("#ibar [data-view=explorer]")
    page.wait_for_selector("#ftree .fd[data-root=workspace]")
    page.wait_for_selector("#ftree .kids[data-root=workspace] .ff")
    page.evaluate(DROP, ["#ftree .fd[data-root=workspace]", ["dropped.txt"]])
    until(lambda: os.path.isfile(os.path.join(folder, "dropped.txt")))
    assert page.errors == []
