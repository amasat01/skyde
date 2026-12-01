"""Content blocks: maths, tables, icons, include and morph."""

import os
import pathlib
import subprocess

import pytest
from helpers import open_edit, save, settle, tab

MATH = r"""# Maths
::: block {#m x=5 y=25 w=60 h=40}
Euler $e^{i\pi}+1=0$ costs \$5 and `$x$` stays.

$$\int_0^1 x^2\,dx=\frac13$$

| Name | Qty | Price |
|:-----|:---:|------:|
| ab | 1 | 2.5 |
| cd | 22 | 10 |
:::
```{code-cell} python
:id: k
:x: 70
:y: 25
:w: 25
:h: 20
x = "$not math$"
```
"""


MORPH = """# One
```{code-cell} python
:id: a
:x: 5
:y: 25
:w: 80
:h: 40
def f(x):
    return x + 1
```

---
# Two
```{code-cell} python
:id: b
:morph-from: a
:x: 5
:y: 25
:w: 80
:h: 40
def f(x, y):
    return x * y
```
"""


def include_status(p, file, token):
    """The status the slides service's include answers for `file` of the deck `talk.md`."""
    return p.evaluate(
        """async ([file, token]) => (await fetch(`/plugins/slides/api/include?token=${token}`, {
            method: "POST",
            headers: { "content-type": "application/json" },
            body: JSON.stringify({ path: "talk.md", file }),
        })).status""",
        [file, token],
    )


def test_maths_and_tables_render_on_the_slide(open_deck):
    p = open_edit(open_deck, MATH)
    p.wait_for_selector(".slide .katex")
    assert (
        p.locator(".slide .md span.math").count() == 2
        and p.locator(".slide .katex-display").count() == 1
    )
    txt = p.inner_text(".slide .block")
    assert "$5" in txt and "$x$" in txt  # escaped dollar and code span untouched
    assert (
        p.locator(".slide .block code", has_text="$x$").count() == 1
        and p.locator(".slide code .katex").count() == 0
    )
    assert "$not math$" in p.inner_text(".cell .editor")  # code cells untouched
    th = p.locator(".block table th")
    assert th.count() == 3
    assert p.evaluate("e => getComputedStyle(e).textAlign", th.nth(1).element_handle()) == "center"
    assert p.evaluate("e => getComputedStyle(e).textAlign", th.nth(2).element_handle()) == "right"
    assert (
        p.evaluate("e => getComputedStyle(e).borderBottomWidth", th.nth(0).element_handle())
        == "2px"
    )
    # KaTeX's faces load on first use: wait for loading to finish (check() is false while a matching
    # face is loading)
    assert p.evaluate("document.fonts.ready.then(() => document.fonts.check('16px KaTeX_Main'))")
    assert not p.errors


def test_a_morph_transition_moves_matching_items_between_slides(open_deck):
    p = open_edit(open_deck, MORPH)
    p.wait_for_selector(".slide .cm-content")
    p.evaluate("location.hash = '#/2'")
    settle(p)
    assert p.locator(".morph-layer").count() == 0  # Edit mode: final code only
    p.evaluate("location.hash = '#/1'")
    settle(p)
    p.click("#present")
    p.wait_for_selector(".deck-root.presenting")
    p.keyboard.press("ArrowRight")
    p.wait_for_selector(".morph-layer .morph-tok")
    assert p.locator("[data-morphing] .cm-editor").count() == 1
    p.wait_for_selector(".morph-layer", state="detached", timeout=5000)
    assert (
        "x * y" in p.inner_text(".slide .cm-content") and p.locator("[data-morphing]").count() == 0
    )
    assert not p.errors


COUNT_TRANSITIONS = (
    "window.__vt = 0; const start = document.startViewTransition.bind(document);"
    "document.startViewTransition = (f) => { window.__vt++; return start(f); };"
    "null"  # a function as the last value would be called by evaluate
)


def test_slides_change_at_once_in_the_editor_and_morph_only_while_presenting(open_deck):
    p = open_edit(open_deck, MORPH)
    p.wait_for_selector(".slide .cm-content")
    p.evaluate(COUNT_TRANSITIONS)
    p.evaluate("location.hash = '#/2'")
    p.wait_for_function(
        "document.querySelector('.slide .cm-content')?.textContent.includes('x * y')"
    )
    assert p.evaluate("window.__vt") == 0
    p.evaluate("location.hash = '#/1'")
    p.wait_for_function(
        "document.querySelector('.slide .cm-content')?.textContent.includes('x + 1')"
    )
    p.click("#present")
    p.wait_for_selector(".deck-root.presenting")
    before = p.evaluate("window.__vt")
    p.keyboard.press("ArrowRight")
    p.wait_for_selector(".morph-layer .morph-tok")
    assert p.evaluate("window.__vt") == before + 1


@pytest.mark.parametrize("transition", ["fade", "push"])
def test_every_transition_runs_only_while_presenting(open_deck, transition):
    p = open_edit(open_deck, f"# One\n\n---\ntransition: {transition}\n---\n\n# Two\n")
    p.evaluate(COUNT_TRANSITIONS)
    p.evaluate("location.hash = '#/2'")
    p.wait_for_function("document.querySelector('.slide h1')?.textContent === 'Two'")
    assert p.evaluate("window.__vt") == 0
    assert "tr" not in p.evaluate("document.documentElement.dataset")  # no fade/push styling left
    p.evaluate("location.hash = '#/1'")
    p.wait_for_function("document.querySelector('.slide h1')?.textContent === 'One'")
    p.click("#present")
    p.wait_for_selector(".deck-root.presenting")
    p.keyboard.press("ArrowRight")
    p.wait_for_function("window.__vt === 1")


def test_morph_none_with_reduced_motion(open_deck):
    p = open_edit(open_deck, MORPH, reduced_motion="reduce")
    p.click("#present")
    p.wait_for_selector(".deck-root.presenting")
    p.keyboard.press("ArrowRight")
    settle(
        p
    )  # morphIn runs in the frame after the swap; with reduced motion it decides synchronously
    assert p.locator(".morph-layer").count() == 0 and "x * y" in p.inner_text(".slide .cm-content")


def test_enter_in_a_table_grid_cell_applies_the_grid_and_escape_discards_it(open_deck, rig):
    p = open_edit(open_deck, MATH)
    p.dblclick(".block table td >> nth=0")
    p.fill("#tblgrid input[data-r='1'][data-c='0']", "kept")
    p.keyboard.press("Enter")
    p.wait_for_selector("#tblgrid", state="detached")
    assert "| kept | 1 | 2.5 |" in save(p, rig)
    p.dblclick(".block table td >> nth=0")
    p.fill("#tblgrid input[data-r='1'][data-c='0']", "dropped")
    p.keyboard.press("Escape")
    p.wait_for_selector("#tblgrid", state="detached")
    assert "dropped" not in save(p, rig)
    assert not p.errors


def test_table_grid_editor_one_undo_step(open_deck, rig):
    p = open_edit(open_deck, MATH)
    p.dblclick(".block table td >> nth=0")
    p.wait_for_selector("#tblgrid")
    p.fill("#tblgrid input[data-r='1'][data-c='0']", "zz")
    p.click("#tblgrid button:has-text('+ Column')")
    p.click("#tblgrid th:nth-child(2) button")  # align column 1: default -> left ...
    p.fill("#tblgrid input[data-r='0'][data-c='3']", "New")
    p.click("#tblgrid .tg-ok")
    p.wait_for_selector("#tblgrid", state="detached")
    t = save(p, rig)
    assert (
        "| Name | Qty | Price | New |" in t
        and "| zz | 1 | 2.5 |  |" in t
        and "Euler $e^{i\\pi}+1=0$ costs \\$5" in t
    )
    assert (
        t.split("```{code-cell}")[1] == MATH.split("```{code-cell}")[1]
    )  # everything else byte-identical
    p.keyboard.press("ControlOrMeta+z")
    t2 = save(p, rig)
    assert t2 == MATH  # one undo step
    assert not p.errors


def test_icons_block_and_picker(open_deck, rig):
    d = "# I\n::: icon {#ic x=10 y=30 w=8 h=14.2 name=heart color=red}\n:::\n"
    p = open_edit(open_deck, d)
    p.wait_for_selector(".slide .block.icon svg path")
    assert (
        p.evaluate("getComputedStyle(document.querySelector('.block.icon')).color")
        == "rgb(255, 0, 0)"
    )
    assert (
        p.get_attribute(".block.icon svg", "stroke") == "currentColor"
        and p.get_attribute(".block.icon svg", "stroke-width") == "2"
    )
    tab(p, "insert")
    p.click("[data-command='slides.shape']")
    p.click("#menu button:text-is('Icon\u2026')")
    p.wait_for_selector("#icon-picker button")
    p.fill("#icon-picker input", "rocket")
    p.wait_for_function("document.querySelectorAll('#icon-picker button').length < 6")
    p.click("#icon-picker button[data-name=rocket]")
    p.wait_for_selector(".slot[data-block] .block.icon >> nth=1")
    t = save(p, rig)
    assert "name=rocket" in t and t.count("::: icon {") == 2
    assert not p.errors


def test_icon_in_deck_check(tmp_path):

    f = os.path.join(tmp_path, "d.md")
    pathlib.Path(f).write_text(
        MORPH + "\n::: icon {#i x=1 y=1 w=5 h=9 name=heart color=red}\n:::\n"
    )
    r = subprocess.run(
        ["node", "tools/deck.mjs", "check", f],
        capture_output=True,
        text=True,
        cwd=pathlib.Path(__file__).resolve().parents[3],
    )
    assert r.returncode == 0, r.stdout


def test_include_splices_read_only(open_deck, rig):
    pathlib.Path(rig.dir.name).mkdir(exist_ok=True)
    pathlib.Path(rig.dir.name, "other.md").write_text(
        "# Inc A\n\n---\n# Inc B\n```{code-cell} python\n:id: ic\nprint(1)\n```\n"
    )
    d = "# Main 1\n\n---\n```{include} other.md\n```\n\n---\n# Main 3\n"
    p = open_edit(open_deck, d)
    p.wait_for_function("document.querySelectorAll('#thumbs .th').length === 4")
    p.evaluate("location.hash = '#/2'")
    settle(p)
    assert "Inc A" in p.inner_text(".slide")
    tab(p, "home")
    p.click("[data-command='slides.delete-slide']")
    p.wait_for_selector("#toast:has-text('edit this slide in other.md')")
    assert p.locator("#thumbs .th").count() == 4
    t = save(p, rig)
    assert t == d  # the file keeps its fence
    p.evaluate("location.hash = '#/1'")
    settle(p)
    p.evaluate("location.hash = '#/4'")
    settle(p)
    assert "Main 3" in p.inner_text(".slide")
    r = include_status(p, "../talk.md", rig.token)
    assert r == 404
    r = include_status(p, "talk.md", rig.token)
    assert r == 404
    r = include_status(p, "other.md", "bad")
    assert r == 403
    assert not p.errors


def test_a_recursive_include_is_refused_with_a_visible_slide(open_deck, rig):
    pathlib.Path(rig.dir.name).mkdir(exist_ok=True)
    pathlib.Path(rig.dir.name, "loop.md").write_text("# L\n\n---\n```{include} talk.md\n```\n")
    p = open_edit(
        open_deck, "# M\n\n---\n```{include} loop.md\n```\n\n---\n```{include} talk.md\n```\n"
    )
    p.wait_for_function("document.querySelectorAll('#thumbs .th').length >= 3")
    p.evaluate("location.hash = '#/2'")
    settle(p)
    assert "recursive include" in p.inner_text(".slide")
    p.evaluate("location.hash = '#/3'")
    settle(p)
    assert "recursive include" in p.inner_text(".slide")
