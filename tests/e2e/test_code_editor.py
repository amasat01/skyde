"""The code editor: files from both Explorer roots, saving, changes on disk, languages, notices."""

import hashlib
import json
import os
import re

import pytest
from helpers import LOCAL, VIEW, connect, plant_listing, put, ratio, refuse_sockets_until, until

SAVE = "ControlOrMeta+S"
PANE = "#editor-area .ed-pane:not([hidden])"
EDITOR = f"{PANE} .cm-content"
BAR = "#ed-bar"
FILES = {
    "tool.py": "def f(x):\n    return x + 1  # note\n",
    "notes.md": "# Title\n\nSome *text*\n",
    "data.json": '{"a": [1, true, null]}\n',
    "conf.yaml": "key: value\nlist:\n  - 1\n",
    "conf.toml": '[table]\nname = "x"\n',
    "run.sh": 'for i in 1 2; do echo "$i"; done\n',
}
DECK = "# Deck\n::: block {#a x=10 y=40 w=30 h=15}\nhello\n:::\n\n---\n# Two\n"


# the Deck tab: the home view of the slides plugin
DECK_TAB = "#ed-tabs [data-view='slides.edit']"


def explorer(p, name=None):
    """Open the Explorer view and, with a name, click that file of the workspace root."""
    p.click("#ibar [data-view=explorer]")
    p.wait_for_selector("#ftree .fd[data-root=workspace]")
    if name:
        p.click(f"#ftree .kids[data-root=workspace] .ff:text-is('{name}')")
        p.wait_for_selector(EDITOR)


def seed(folder, files=FILES):
    for name, text in files.items():
        put(f"{folder}/{name}", text)


def type_at_end(p, text):
    p.click(EDITOR)
    p.keyboard.press("ControlOrMeta+End")
    p.keyboard.type(text)


def on_disk(folder, name):
    with open(f"{folder}/{name}") as f:
        return f.read()


def test_a_workspace_lists_both_roots_and_a_plain_deck_only_its_folder(workspace_page, open_deck):
    page, folder, _ = workspace_page
    seed(folder)
    explorer(page)
    assert page.locator("#ftree > .fd").all_inner_texts() == ["▾ Workspace", "▾ Target folder"]
    page.wait_for_selector("#ftree .kids[data-root=workspace] .ff:text-is('tool.py')")
    # the target folder is listed by its own request, which may answer after the workspace one
    page.wait_for_selector("#ftree .kids[data-root=target] .fd")
    assert page.inner_text("#froot") == ""  # the roots are their own rows
    assert page.errors == []


def test_a_plain_deck_shows_the_target_folder_without_root_rows(open_deck, rig):
    plant_listing(rig.world)
    p = open_deck("# One\n", **VIEW)
    rig.connect(LOCAL)
    p.click("#ibar [data-view=explorer]")
    p.wait_for_selector("#ftree > .fd")
    assert p.locator("#ftree .fd[data-root=workspace]").count() == 0


def test_a_workspace_file_is_edited_and_saved_with_cmd_s_and_the_deck_is_not(workspace_page):
    page, folder, _ = workspace_page
    seed(folder)
    explorer(page, "tool.py")
    assert page.inner_text("#ed-tabs .ed-tab[aria-selected=true]") == "tool.py"
    type_at_end(page, "# more")
    assert "dirty" in page.get_attribute("#ed-tabs .ed-tab[aria-selected=true]", "class")
    page.keyboard.press(SAVE)
    until(lambda: on_disk(folder, "tool.py").endswith("# more"))
    until(
        lambda: "dirty" not in page.get_attribute("#ed-tabs .ed-tab[aria-selected=true]", "class")
    )
    assert page.is_hidden("#dirty") and page.errors == []
    page.click(DECK_TAB)
    assert page.is_hidden("#editor-area") and page.is_visible("#stage")


def test_on_a_code_tab_the_last_shown_ribbon_group_has_no_divider(workspace_page):
    page, folder, _ = workspace_page
    seed(folder)
    explorer(page, "tool.py")
    for name in ("code", "view"):  # each also holds deck groups, hidden on a code tab
        page.click(f"#tab-{name}")
        shown = page.locator(f"#rgroups [data-panel={name}] .rb-group:visible")
        assert shown.last.evaluate("(g) => getComputedStyle(g).borderRightWidth") == "0px"


def test_on_a_code_tab_quick_access_acts_on_the_file_and_the_notes_pane_is_hidden(workspace_page):
    page, folder, _ = workspace_page
    seed(folder)
    assert page.is_visible("#notes-pane")
    explorer(page, "tool.py")
    assert page.is_hidden("#notes-pane")
    type_at_end(page, "A")
    page.keyboard.press("ControlOrMeta+Home")
    page.keyboard.type("B")  # not next to "A": a second undo step
    page.keyboard.press("ControlOrMeta+Z")  # the editor's own undo, taken once
    page.click("#save-btn")
    until(lambda: on_disk(folder, "tool.py") == FILES["tool.py"] + "A")
    tab = "#ed-tabs .ed-tab[aria-selected=true]"
    until(lambda: "dirty" not in page.get_attribute(tab, "class"))
    type_at_end(page, "C")
    page.click("#undo-btn")
    until(lambda: "dirty" not in page.get_attribute(tab, "class"))
    assert page.is_hidden("#dirty") and page.errors == []  # the deck was not touched
    page.click(DECK_TAB)
    assert page.is_visible("#notes-pane")


def test_the_file_opened_last_is_shown_when_an_earlier_read_answers_late(workspace_page):
    page, folder, _ = workspace_page
    seed(folder)
    held = []  # the reply to the first open, sent on only after the second file is shown

    def hold_first_read(ws):
        server = ws.connect_to_server()

        def from_host(message):
            event = json.loads(message)
            if event.get("ev") == "file" and event.get("tag") == "edit:workspace:tool.py":
                held.append((ws, message))
            else:
                ws.send(message)

        server.on_message(from_host)

    page.route_web_socket(re.compile(r"/ws\b"), hold_first_read)
    page.reload()  # the page's socket now runs through the route
    page.wait_for_selector(".slide")
    explorer(page)
    page.click("#ftree .kids[data-root=workspace] .ff:text-is('tool.py')")
    page.click("#ftree .kids[data-root=workspace] .ff:text-is('notes.md')")
    tab = "#ed-tabs .ed-tab[aria-selected=true]"
    until(lambda: page.locator(tab).count() == 1 and page.inner_text(tab) == "notes.md")
    until(lambda: len(held) == 1)
    ws, message = held[0]
    ws.send(message)
    until(lambda: page.locator("#ed-tabs .ed-tab:text-is('tool.py')").count() == 1)
    assert page.inner_text(tab) == "notes.md"


def test_a_target_file_is_saved_with_the_hash_it_was_read_at(open_deck, rig):
    first = "VALUE = 7\nprint(VALUE)\n"
    rig.world.plant("helper.py", first)
    p = open_deck("# One\n", **VIEW)
    rig.connect(LOCAL)
    p.click("#ibar [data-view=explorer]")
    p.wait_for_selector("#ftree .ff.py")
    p.click("#ftree .ff.py")
    p.wait_for_selector(EDITOR)
    type_at_end(p, "# t")
    p.keyboard.press(SAVE)
    until(lambda: any(o["op"] == "write_file" for o in rig.ops))
    sent = next(o for o in rig.ops if o["op"] == "write_file")
    assert sent["base"] == hashlib.sha256(first.encode()).hexdigest()
    until(lambda: rig.world.read("helper.py").endswith("# t"))


def test_a_clean_tab_reloads_silently_and_a_dirty_tab_offers_reload_or_keep_mine(workspace_page):
    page, folder, _ = workspace_page
    seed(folder)
    explorer(page, "notes.md")
    put(f"{folder}/notes.md", "# Changed outside\n")
    until(lambda: "Changed outside" in page.inner_text(EDITOR))
    assert page.is_hidden(BAR)
    type_at_end(page, "mine")
    put(f"{folder}/notes.md", "# Changed again\n")
    page.wait_for_selector(f"{BAR}:not([hidden])")
    assert "Changed on disk" in page.inner_text(BAR)
    page.click(f"{BAR} button:text-is('Reload')")
    until(lambda: "Changed again" in page.inner_text(EDITOR))
    assert page.is_hidden(BAR)
    type_at_end(page, "kept")
    put(f"{folder}/notes.md", "# Third\n")
    page.wait_for_selector(f"{BAR}:not([hidden])")
    page.click(f"{BAR} button:text-is('Keep mine')")
    until(lambda: on_disk(folder, "notes.md").endswith("kept"))
    assert "Third" not in on_disk(folder, "notes.md") and page.errors == []


def test_a_file_changed_between_the_read_and_the_watch_reaches_the_open_tab(workspace_page):
    page, folder, _ = workspace_page
    seed(folder)
    held = []  # the watch of the opened file, sent to the host only after the file changed

    def hold_the_watch(ws):
        server = ws.connect_to_server()

        def from_page(message):
            op = json.loads(message) if isinstance(message, str) else {}
            if op.get("op") == "watch_files" and "notes.md" in op["paths"] and not held:
                held.append((server, message))
            else:
                server.send(message)

        ws.on_message(from_page)
        server.on_message(ws.send)

    page.route_web_socket(re.compile(r"/ws\b"), hold_the_watch)
    page.reload()  # the page's socket now runs through the route
    page.wait_for_selector(".slide")
    explorer(page, "notes.md")
    until(lambda: len(held) == 1)
    put(f"{folder}/notes.md", "# Changed before the watch\n")
    server, message = held[0]
    server.send(message)
    until(lambda: "Changed before the watch" in page.inner_text(EDITOR))


def test_a_save_over_a_changed_file_is_refused_and_offers_the_choice(workspace_page):
    page, folder, _ = workspace_page
    seed(folder)
    explorer(page, "run.sh")
    type_at_end(page, " # x")
    # the file changes and the page saves before the watch has reported it
    page.evaluate("document.querySelector('#ed-bar').hidden = true")
    put(f"{folder}/run.sh", "echo other\n")
    page.keyboard.press(SAVE)
    page.wait_for_selector(f"{BAR}:not([hidden])")
    assert "Changed on disk" in page.inner_text(BAR)
    assert on_disk(folder, "run.sh") == "echo other\n"


def test_each_language_highlights_and_the_deck_file_marks_its_syntax(workspace_page):
    page, folder, _ = workspace_page
    seed(folder)
    put(f"{folder}/talk.md", DECK)
    page.wait_for_function("document.querySelector('#stage').textContent.includes('Deck')")
    explorer(page)
    for name in FILES:
        page.click(f"#ftree .kids[data-root=workspace] .ff:text-is('{name}')")
        page.wait_for_selector(EDITOR)
        until(lambda: page.locator(f"{EDITOR} .cm-line span[class]").count() >= 1)
    page.click("#ftree .kids[data-root=workspace] .ff:text-is('talk.md')")
    until(lambda: page.locator(f"{EDITOR} .cm-deck-break").count() == 1)
    assert page.locator(f"{EDITOR} .cm-deck-attrs").inner_text() == "{#a x=10 y=40 w=30 h=15}"
    page.click("#ed-tabs .ed-tab:text-is('notes.md')")
    assert page.locator(f"{EDITOR} .cm-deck-break").count() == 0  # a plain Markdown file


def test_a_big_or_binary_file_opens_read_only_with_a_notice(workspace_page):
    page, folder, _ = workspace_page
    put(f"{folder}/big.txt", "line of text\n" * 30000)
    with open(f"{folder}/blob.bin", "wb") as f:
        f.write(b"\x00\x01\x02binary")
    explorer(page, "big.txt")
    assert "Larger than 256 KB" in page.inner_text(BAR)
    assert page.get_attribute(EDITOR, "contenteditable") == "false"
    page.click(EDITOR)
    page.keyboard.press(SAVE)
    page.wait_for_selector("#toast:has-text('read-only')")
    page.click("#ftree .kids[data-root=workspace] .ff:text-is('blob.bin')")
    until(lambda: "not a text file" in page.inner_text(BAR))
    assert os.path.getsize(f"{folder}/big.txt") == 13 * 30000 and page.errors == []


def test_find_and_replace_use_the_search_panel(workspace_page):
    page, folder, _ = workspace_page
    seed(folder)
    explorer(page, "notes.md")
    page.click(EDITOR)
    page.keyboard.press("ControlOrMeta+F")
    page.wait_for_selector("#editor-area .cm-search")
    page.fill("#editor-area .cm-search [name=search]", "Title")
    page.fill("#editor-area .cm-search [name=replace]", "Heading")
    page.click("#editor-area .cm-search [name=replaceAll]")
    until(lambda: "# Heading" in page.inner_text(EDITOR))


def test_presenting_hides_the_editor_area_and_the_tabs(workspace_page):
    page, folder, _ = workspace_page
    seed(folder)
    explorer(page, "notes.md")
    page.evaluate("window.__skydeTest.present()")
    until(
        lambda: page.evaluate(
            "document.querySelector('.deck-root').classList.contains('presenting')"
        )
    )
    assert page.is_hidden("#editor-area") and page.is_hidden("#ed-tabs")


def test_markdown_headings_and_emphasis_are_styled_like_code_is(workspace_page):
    page, folder, _ = workspace_page
    seed(folder)
    explorer(page, "notes.md")
    style = (
        "(t) => { const s = [...document.querySelectorAll('%s .cm-line span')]"
        ".find((x) => x.textContent.trim() === t); return s && getComputedStyle(s); }"
    ) % EDITOR
    until(lambda: page.evaluate(f"({style})('Title')?.fontWeight") == "700")
    assert page.evaluate(f"({style})('text')?.fontStyle") == "italic"


def colours(page, selector):
    """(text colour, background colour) of the first match, as computed CSS strings."""
    return page.evaluate(
        "(s) => { const c = getComputedStyle(document.querySelector(s));"
        " return [c.color, c.backgroundColor]; }",
        selector,
    )


@pytest.mark.parametrize("theme", ["glass", "expressive"])
def test_the_search_panel_is_legible_in_dark_mode(workspace_page, theme):
    page, folder, _ = workspace_page
    seed(folder)
    page.evaluate(
        f"localStorage.setItem('skyde.theme', '{theme}'); "
        "localStorage.setItem('skyde.mode', 'dark')"
    )
    page.reload()
    page.wait_for_selector(".slide")
    explorer(page, "notes.md")
    page.click(EDITOR)
    page.keyboard.press("ControlOrMeta+F")
    page.wait_for_selector("#editor-area .cm-search")
    for selector in ("[name=search]", "[name=replace]", "[name=next]", "[name=replaceAll]"):
        text, fill = colours(page, f"#editor-area .cm-search {selector}")
        assert ratio(text, fill) >= 4.5, (theme, selector, text, fill)


def test_find_opens_the_editors_panel_in_a_file_tab_and_the_find_bar_on_the_deck(workspace_page):
    page, folder, _ = workspace_page
    seed(folder)
    explorer(page, "notes.md")
    page.click(EDITOR)
    page.keyboard.press("ControlOrMeta+F")
    page.wait_for_selector("#editor-area .cm-search")
    assert page.is_hidden("#find")
    page.click(DECK_TAB)
    page.keyboard.press("ControlOrMeta+F")
    page.wait_for_selector("#find:not([hidden])")


@pytest.mark.parametrize("theme", ["glass", "expressive"])
def test_the_selected_search_match_keeps_comment_and_keyword_text_legible_in_dark(
    workspace_page, theme
):
    page, folder, _ = workspace_page
    put(f"{folder}/code.py", "def f():\n    # say hello\n    return 1\n")
    page.evaluate(
        f"localStorage.setItem('skyde.theme', '{theme}'); "
        "localStorage.setItem('skyde.mode', 'dark')"
    )
    page.reload()
    page.wait_for_selector(".slide")
    explorer(page, "code.py")
    page.click(EDITOR)
    page.keyboard.press("ControlOrMeta+F")
    for word in ("hello", "return"):  # a comment token, then a keyword token
        page.fill("#editor-area .cm-search [name=search]", word)
        page.click("#editor-area .cm-search [name=next]")  # selects the first match
        page.wait_for_selector(".cm-searchMatch-selected")
        text, fill = page.evaluate(
            "() => { const m = document.querySelector('.cm-searchMatch-selected');"
            " const t = getComputedStyle(m.querySelector('span') || m);"
            " return [t.color, getComputedStyle(m).backgroundColor]; }"
        )
        assert ratio(text, fill) >= 4.5, (theme, word, text, fill)


def test_the_search_panel_is_compact_and_its_checkboxes_sit_on_their_labels(workspace_page):
    page, folder, _ = workspace_page
    seed(folder)
    explorer(page, "notes.md")
    page.click(EDITOR)
    page.keyboard.press("ControlOrMeta+F")
    page.wait_for_selector("#editor-area .cm-search")
    toolbar = page.locator("#editor-area .fact button:visible").first.bounding_box()["height"]
    for button in page.locator("#editor-area .cm-search button[name=next]").all():
        assert button.bounding_box()["height"] <= toolbar
    middles = page.evaluate(
        "() => [...document.querySelectorAll('#editor-area .cm-search label')].map((l) => {"
        " const c = l.querySelector('input').getBoundingClientRect();"
        " const r = document.createRange(); r.selectNodeContents(l);"
        " const t = [...l.childNodes].find((n) => n.nodeType === 3);"
        " r.selectNodeContents(t); const b = r.getBoundingClientRect();"
        " return [c.top + c.height / 2, b.top + b.height / 2]; })"
    )
    assert len(middles) == 3 and all(abs(c - t) <= 1 for c, t in middles), middles


def test_the_first_search_row_shares_one_vertical_centre(workspace_page):
    page, folder, _ = workspace_page
    seed(folder)
    explorer(page, "notes.md")
    page.click(EDITOR)
    page.keyboard.press("ControlOrMeta+F")
    page.wait_for_selector("#editor-area .cm-search")
    centres = page.evaluate(
        "() => { const mid = (e) => { const b = e.getBoundingClientRect();"
        " return b.top + b.height / 2; }; const p = document.querySelector('.cm-search');"
        " return { next: mid(p.querySelector('[name=next]')),"
        " field: mid(p.querySelector('[name=search]')),"
        " labels: [...p.querySelectorAll('label')].map(mid),"
        " replace: mid(p.querySelector('[name=replace]')) }; }"
    )
    assert len(centres["labels"]) == 3
    assert all(abs(c - centres["next"]) <= 1 for c in centres["labels"] + [centres["field"]])
    assert centres["replace"] > centres["next"] + 10  # the replace row is still below


def test_a_narrow_editor_wraps_the_search_panel_without_overflow_and_keeps_rows_centred(
    workspace_page,
):
    page, folder, _ = workspace_page
    seed(folder)
    explorer(page, "notes.md")
    page.evaluate(
        "() => { const a = document.querySelector('#editor-area');"
        " a.style.right = 'auto'; a.style.width = '400px'; }"
    )
    page.click(EDITOR)
    page.keyboard.press("ControlOrMeta+F")
    page.wait_for_selector("#editor-area .cm-search")
    rows = page.evaluate(
        "() => { const p = document.querySelector('.cm-search');"
        " const edge = p.getBoundingClientRect().right;"
        " const box = (e) => { const b = e.getBoundingClientRect();"
        " return { mid: b.top + b.height / 2, over: b.right > edge + 0.5 }; };"
        " const q = (s) => [...p.querySelectorAll(s)].map(box);"
        " return { scroll: p.scrollWidth - p.clientWidth,"
        " first: q('[name=search], [name=next], [name=prev], [name=select]'),"
        " second: q('[name=replace], [name=replaceAll]'), labels: q('label') }; }"
    )
    assert rows["scroll"] <= 0, rows
    for group in ("first", "second", "labels"):
        boxes = rows[group]
        assert boxes and not any(b["over"] for b in boxes), (group, rows)
        assert all(abs(b["mid"] - boxes[0]["mid"]) <= 1 for b in boxes), (group, rows)
    assert rows["second"][0]["mid"] > rows["first"][0]["mid"] + 10
    assert rows["labels"][0]["mid"] > rows["second"][0]["mid"] + 10


# ---- Python files: lint markers, run, format on save

DOT = "#editor-area .ed-pane:not([hidden]) .cm-lint-dot"
OUT = "#editor-area .ed-pane:not([hidden]) .ed-out-body"
FORMAT_BOX = "#ap-format"


def replace_text(p, text):
    """Select the whole editor text and type `text` over it."""
    p.click(EDITOR)
    p.keyboard.press("ControlOrMeta+A")
    p.keyboard.type(text)


def open_settings(p):
    """Open the Settings page of the File backstage."""
    p.click("#tab-file")
    p.click('#bs-nav [data-page="settings"]')


def test_a_syntax_error_is_marked_in_the_gutter_and_clears_after_the_fix_and_save(
    with_ruff, workspace_page
):
    page, folder, _ = workspace_page
    seed(folder, {"bad.py": "def f(:\n    pass\n"})
    explorer(page, "bad.py")
    page.wait_for_selector(DOT)
    assert page.locator(DOT).count() == 1 and page.get_attribute(DOT, "title")
    assert page.locator("#editor-area .cm-lint-line").count() == 1
    replace_text(page, "x = 1")
    assert page.locator(DOT).count() == 1  # the marker waits for the next save
    page.keyboard.press(SAVE)
    page.wait_for_selector(DOT, state="detached")
    assert page.errors == []


def test_without_ruff_the_syntax_check_marks_the_file_and_the_format_toggle_says_why(
    without_ruff, workspace_page
):
    page, folder, _ = workspace_page
    seed(folder, {"bad.py": "def f(:\n    pass\n"})
    explorer(page, "bad.py")
    page.wait_for_selector(DOT)
    open_settings(page)
    assert page.is_disabled(FORMAT_BOX)
    assert "ruff was not found" in page.inner_text("#ap-format-note")


def test_run_selection_shows_the_output_of_the_selected_text_or_line(workspace_page):
    page, folder, rig = workspace_page
    seed(folder, {"run.py": 'x = "png"\nprint("stream")\n'})
    connect(page)
    explorer(page, "run.py")
    page.click("#frun-selection")
    until(lambda: any(op["op"] == "execute" for op in rig.ops))
    assert rig.ops[-1]["code"] == 'x = "png"'  # nothing selected: the line
    page.wait_for_selector(f"{OUT} pre:text-is('42')")
    page.click(EDITOR)
    page.keyboard.press("ControlOrMeta+End")
    page.keyboard.press("Shift+ArrowUp")
    page.keyboard.press("Shift+Enter")  # the key runs the selection and types nothing
    until(lambda: rig.ops[-1]["code"].startswith('print("stream")'))
    page.wait_for_selector(f"{OUT} pre:has-text('hello red')")
    assert on_disk(folder, "run.py") == 'x = "png"\nprint("stream")\n'
    assert page.locator(f"{EDITOR} .cm-line").count() == 3  # no newline was typed


def test_run_file_runs_the_whole_text_and_shows_the_error(workspace_page):
    page, folder, rig = workspace_page
    seed(folder, {"all.py": "x = 1\nraise ValueError('error')\n"})
    connect(page)
    explorer(page, "all.py")
    page.click("#frun-file")
    until(lambda: any(op["op"] == "execute" for op in rig.ops))
    assert rig.ops[-1]["code"] == "x = 1\nraise ValueError('error')\n"
    page.wait_for_selector(f"{OUT} .error:has-text('ValueError: bad')")
    page.click(EDITOR)
    page.keyboard.press("ControlOrMeta+Shift+Enter")
    until(lambda: len([o for o in rig.ops if o["op"] == "execute"]) == 2)


def test_a_run_without_a_kernel_says_so_in_the_strip(workspace_page):
    page, folder, rig = workspace_page
    seed(folder, {"run.py": "x = 1\n"})
    explorer(page, "run.py")
    page.click("#frun-file")
    page.wait_for_selector(f"{OUT} .error:has-text('not connected')")
    assert not any(op["op"] == "execute" for op in rig.ops)


def test_run_buttons_belong_to_python_files_only(workspace_page):
    page, folder, _ = workspace_page
    seed(folder)
    explorer(page, "notes.md")
    assert page.is_hidden("#frun-file") and page.is_hidden("#frun-selection")


def test_format_on_save_is_off_by_default_and_when_on_formats_with_ruff(with_ruff, workspace_page):
    page, folder, _ = workspace_page
    seed(folder, {"fmt.py": "x   =   {'a':1}\n"})
    explorer(page, "fmt.py")
    page.wait_for_selector(DOT, state="detached")
    open_settings(page)
    assert not page.is_checked(FORMAT_BOX) and page.is_enabled(FORMAT_BOX)
    page.keyboard.press("Escape")
    type_at_end(page, "# n")
    page.keyboard.press(SAVE)
    until(lambda: on_disk(folder, "fmt.py").endswith("# n"))
    assert on_disk(folder, "fmt.py") == "x   =   {'a':1}\n# n"  # saved as typed
    open_settings(page)
    page.check(FORMAT_BOX)
    page.keyboard.press("Escape")
    type_at_end(page, "\ny   =   2\n")
    page.keyboard.press(SAVE)
    until(lambda: on_disk(folder, "fmt.py") == 'x = {"a": 1}\n# n\ny = 2\n')
    assert page.locator(f"{EDITOR} .cm-line").all_inner_texts() == [
        'x = {"a": 1}',
        "# n",
        "y = 2",
        "\n",  # the empty last line, as inner_text renders it
    ]  # the editor shows the formatted text


def test_the_explorer_opened_before_the_socket_lists_its_folders_once_the_socket_opens(
    workspace_page,
):
    page, folder, _ = workspace_page
    seed(folder)
    let_through = refuse_sockets_until(page)  # until the Explorer has asked for its folders
    page.reload()
    page.wait_for_selector(".slide")
    page.click("#ibar [data-view=explorer]")
    page.wait_for_selector("#ftree .fd[data-root=workspace]")
    let_through()
    page.wait_for_selector("#ftree .kids[data-root=workspace] .ff:text-is('notes.md')")


@pytest.mark.parametrize("theme", ["glass", "expressive"])
def test_the_caret_of_a_file_tab_is_visible_in_dark_mode(workspace_page, theme):
    page, folder, _ = workspace_page
    seed(folder)
    page.evaluate(
        f"localStorage.setItem('skyde.theme', '{theme}'); "
        "localStorage.setItem('skyde.mode', 'dark')"
    )
    page.reload()
    page.wait_for_selector(".slide")
    explorer(page, "notes.md")
    page.click(EDITOR)
    page.wait_for_selector("#editor-area .cm-cursor")
    caret, ground = page.evaluate(
        """() => {
          const caret = getComputedStyle(document.querySelector('#editor-area .cm-cursor'))
            .borderLeftColor;
          // the colour the caret is drawn on: the nearest painted background behind the editor
          let el = document.querySelector('#editor-area .cm-content'), ground = '';
          for (; el; el = el.parentElement) {
            const c = getComputedStyle(el).backgroundColor;
            if (c !== 'rgba(0, 0, 0, 0)' && c !== 'transparent') { ground = c; break; }
          }
          return [caret, ground];
        }"""
    )
    # WCAG's minimum contrast for a non-text interface mark
    assert ratio(caret, ground) >= 3, (theme, caret, ground)


def test_a_long_file_scrolls_inside_its_tab_and_the_app_bars_stay(workspace_page):
    page, folder, _ = workspace_page
    put(f"{folder}/long.py", "".join(f"line_{i} = {i}\n" for i in range(400)))
    explorer(page, "long.py")
    bars_top = page.evaluate("document.getElementById('top').getBoundingClientRect().top")
    page.hover(f"{PANE} .cm-scroller")
    page.mouse.wheel(0, 600)
    until(lambda: page.evaluate(f"document.querySelector('{PANE} .cm-scroller').scrollTop") > 0)
    sizes = page.evaluate(
        f"""() => {{
          const editor = document.querySelector('{PANE} .cm-editor');
          const pane = editor.closest('.ed-pane');
          return [editor.getBoundingClientRect().height, pane.getBoundingClientRect().height,
                  document.scrollingElement.scrollTop,
                  document.getElementById('top').getBoundingClientRect().top];
        }}"""
    )
    editor_h, pane_h, page_scrolled, bars_after = sizes
    assert editor_h <= pane_h
    assert (page_scrolled, bars_after) == (0, bars_top)
