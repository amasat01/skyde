"""Tests of dropping folders onto the page.

Relative paths are kept and empty folders are created on the host.
"""

from helpers import LOCAL, VIEW, plant_listing, until

DECK = """---
env_file: .env
---
# One
```{code-cell} python
:id: a
:x: 5
:y: 20
:w: 40
:h: 30
x = 1
```
```{code-cell} python
:id: b
:x: 50
:y: 20
:w: 40
:h: 30
y = 2
```

---

# Two
```{code-cell} python
:id: c
z = 3
```
"""


def test_dropped_folder_keeps_relative_paths(open_deck, rig):
    plant_listing(rig.world)
    p = open_deck(DECK, **VIEW)
    rig.connect(LOCAL)
    p.click("#ibar [data-view=explorer]")
    p.wait_for_selector("#ftree .fd")
    p.evaluate("""() => {  // a dropped folder: entries as the browser reports them
      const file = (n) => ({ isFile: true, isDirectory: false, name: n, file: (ok) =>
        ok(new File([n], n)) });
      const dir = (n, kids) => ({ isFile: false, isDirectory: true, name: n, createReader() {
        let done = false; return { readEntries: (ok) => { ok(done ? [] : kids); done = true; } };
        } });
      const tree = dir("proj", [file("a.txt"), dir("sub", [file("b.txt")])]);
      const dt = { files: [], types: ["Files"],
        items: [{ kind: "file", getAsFile: () => null, webkitGetAsEntry: () => tree }] };
      const ev = new DragEvent("drop", { bubbles: true, cancelable: true });
        Object.defineProperty(ev, "dataTransfer", { value: dt });
      document.querySelector("#ftree").dispatchEvent(ev); }""")
    until(lambda: rig.world.path("proj/sub/b.txt").exists())
    assert rig.world.read("proj/a.txt") == "a.txt"
    assert rig.world.read("proj/sub/b.txt") == "b.txt" and p.errors == []


def test_dropped_empty_folder_is_created_on_the_host(open_deck, rig):
    plant_listing(rig.world)
    p = open_deck("# One\n", **VIEW)
    rig.connect(LOCAL)
    p.click("#ibar [data-view=explorer]")
    p.wait_for_selector("#ftree .fd")
    p.evaluate("""() => {
      const dir = (n, kids) => ({ isFile: false, isDirectory: true, name: n, createReader() {
        let done = false; return { readEntries: (ok) => { ok(done ? [] : kids); done = true; } };
        } });
      const dt = { files: [], items: [{ kind: "file", getAsFile: () => null,
        webkitGetAsEntry: () => dir("proj", [dir("empty",
        [])]) }], types: ["Files"] };
      const ev = new DragEvent("drop", { bubbles: true, cancelable: true });
        Object.defineProperty(ev, "dataTransfer", { value: dt });
      document.querySelector("#ftree").dispatchEvent(ev); }""")
    until(lambda: rig.world.path("proj/empty").is_dir())
    assert p.errors == []
