"""The files panel: browsing the host, dropping files and folders, and the folder popover."""

from helpers import LOCAL, VIEW, plant_listing, until

DECK = "---\ntitle: x\n---\n# One\n"


def open_page(open_deck):
    p = open_deck(DECK, **VIEW)
    p.wait_for_selector(".slide")
    return p


def test_files_tab_lazy_tree_opens_files_in_the_editor_with_insert_and_copy(open_deck, rig):
    plant_listing(rig.world)
    p = open_page(open_deck)
    rig.connect(LOCAL)
    assert p.is_visible("#thumbs") and p.is_hidden("#files")
    p.click("#ibar [data-view=explorer]")
    p.wait_for_selector("#ftree .fd")
    assert p.is_hidden("#thumbs") and p.is_visible("#files")
    first = p.sent("list_dir")[-1]
    assert first["tag"].startswith("tree:") and first["target"]["kind"] == "local"
    assert [t for t in p.locator("#ftree > button").all_inner_texts()] == [
        "▸ data",
        "▸ proj",
        "helper.py",
        "notes.txt",
        "talk.md",  # the deck's own files are in the listed folder too
        "talk.md.outputs.json",
    ]
    assert p.evaluate(
        "getComputedStyle(document.querySelector('#ftree .ff.py')).fontWeight"
    ) != p.evaluate("getComputedStyle(document.querySelector('#ftree .ff:not(.py)')).fontWeight")
    assert p.is_hidden("#dirs")  # the connection popover's browser ignores tree events
    n = len(p.sent("list_dir"))
    p.click("#ftree .fd:has-text('proj')")
    until(lambda: len(p.sent("list_dir")) == n + 1)
    assert (
        p.sent("list_dir")[-1]["path"].endswith("/proj")
        and p.sent("list_dir")[-1]["tag"] == "tree:target:" + p.sent("list_dir")[-1]["path"]
    )
    p.wait_for_selector("#ftree .kids .ff")
    assert "▾" in p.inner_text("#ftree .fd:has-text('proj')")
    p.click("#ftree .fd:has-text('proj')")
    assert p.is_hidden("#ftree .kids")  # collapses; reopening does not re-ask
    p.click("#ftree .fd:has-text('proj')")
    assert len(p.sent("list_dir")) == n + 1
    p.click("#ftree .kids .ff.py")
    until(lambda: p.sent("read_file"))
    p.wait_for_selector("#editor-area:not([hidden]) .cm-content")
    assert (
        p.sent("read_file")[-1]["path"].endswith("/helper.py")
        and p.inner_text("#editor-area .cm-content").strip() == "VALUE = 7\nprint(VALUE)"
        and p.inner_text("#ed-tabs .ed-tab[aria-selected=true]") == "helper.py"
    )
    p.click("#fins")
    p.wait_for_function("document.querySelector('.cell') !== null")
    assert p.locator(".cell").count() == 1 and "VALUE = 7" in p.evaluate(
        (
            "document.querySelector('.cell .cm-content, .cell textarea, .cell').value || "
            "document.querySelector('.cell').textContent"
        )
    )
    p.evaluate(
        "navigator.clipboard.writeText = (t) => { window.__copied = t; return Promise.resolve(); }"
    )
    p.click("#fcopy")
    p.wait_for_function("window.__copied && window.__copied.endsWith('/helper.py')")
    p.click("#ed-tabs [aria-label='Close helper.py']")
    assert p.is_hidden("#editor-area") and p.is_hidden("#ed-tabs")
    p.click("#frefresh")
    until(lambda: len(p.sent("list_dir")) == n + 2)
    p.click("#ibar [data-view='slides.slides']")
    assert p.is_visible("#thumbs") and p.is_hidden("#files") and p.errors == []


def test_files_tree_follows_the_session_folder(open_deck, rig):
    talk = f"{plant_listing(rig.world)}/talk"
    rig.world.plant("talk/slides.md", "x")
    p = open_page(open_deck)
    rig.connect(LOCAL)
    p.click("#ibar [data-view=explorer]")
    p.wait_for_selector("#ftree .fd")
    p.host_event(
        {
            "ev": "state",
            "conn": "connected",
            "kernel": "idle",
            "target": {"host": ""},
            "detail": "",
            "cwd": talk,
        }
    )
    until(lambda: any(m["path"] == talk for m in p.sent("list_dir")))
    p.wait_for_function(f"document.querySelector('#froot')?.textContent === '{talk}'")


DROP = """([sel, names, kind]) => {
  const dt = new DataTransfer(); for (const n of names) dt.items.add(new File([n + "-data"], n));
  const t = document.querySelector(sel); t.dispatchEvent(new DragEvent(kind, { dataTransfer: dt,
    bubbles: true, cancelable: true })); }"""


def tree(open_deck, rig):
    plant_listing(rig.world)
    p = open_deck(DECK, **VIEW)
    p.wait_for_selector(".slide")
    rig.connect(LOCAL)  # the host lists the target's folders once it is connected
    p.click("#ibar [data-view=explorer]")
    p.wait_for_selector("#ftree .fd")
    return p


def test_drop_on_folder_row_uploads_each_file_and_refreshes(open_deck, rig):
    p = tree(open_deck, rig)
    p.evaluate(DROP, ["#ftree .fd[data-path$='/proj']", ["a.txt"], "dragover"])
    assert "drop" in p.get_attribute("#ftree .fd[data-path$='/proj']", "class")
    n = len(p.sent("list_dir"))
    p.evaluate(DROP, ["#ftree .fd[data-path$='/proj']", ["a.txt", "b.txt"], "drop"])
    until(lambda: rig.world.path("proj/b.txt").exists())
    assert [rig.world.read(f"proj/{name}") for name in ("a.txt", "b.txt")] == [
        "a.txt-data",
        "b.txt-data",
    ]
    assert "drop" not in p.get_attribute("#ftree .fd[data-path$='/proj']", "class")
    until(lambda: len(p.sent("list_dir")) > n)
    p.wait_for_selector("#ftree .kids .ff")
    assert p.is_hidden("#fup .up") or p.locator("#fup .up").count() == 0
    assert p.errors == []


def test_drop_on_empty_tree_goes_to_the_root_and_conflict_asks(open_deck, rig):
    rig.world.plant("dup.txt", "mine")
    p = tree(open_deck, rig)
    p.evaluate(DROP, ["#ftree", ["dup.txt"], "drop"])
    p.wait_for_selector("#fup .ask")
    assert "Replace dup.txt?" in p.inner_text("#fup .ask")
    p.click("#fup .ask >> text=Skip")
    p.wait_for_selector("#fup .ask", state="detached")
    assert rig.world.read("dup.txt") == "mine"  # skipped: nothing was written
    p.evaluate(DROP, ["#ftree", ["dup.txt"], "drop"])
    p.wait_for_selector("#fup .ask")
    p.click("#fup .ask >> text=Replace all")
    until(lambda: rig.world.read("dup.txt") == "dup.txt-data")
    assert p.errors == []


def test_drag_a_file_row_out_sets_download_url(open_deck, rig):
    p = tree(open_deck, rig)
    p.hover("#ftree .ff.py")
    p.wait_for_function(
        "document.querySelector('#ftree .ff.py').dataset.dl"
    )  # the one-time link is made on hover (a drag cannot wait for a request)
    url = p.evaluate(
        """() => { const dt = new DataTransfer();
              document.querySelector('#ftree .ff.py').dispatchEvent(new DragEvent('dragstart', {
              dataTransfer: dt, bubbles: true })); return dt.getData('DownloadURL'); }"""
    )
    kind, name, rest = url.split(":", 2)
    assert (
        kind == "application/octet-stream"
        and name == "helper.py"
        and "/dl/" in rest
        and "token" not in rest
    )  # a one-time link, never the page token
