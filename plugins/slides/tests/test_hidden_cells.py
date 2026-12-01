"""A cell hidden from the show: faded in the editor, absent while presenting, still runnable."""

from helpers import VIEW, centre, connect, css, open_presenter, ready, save, until

D = """# H
```{code-cell} python
:id: h
:show: none
:run: enter
:x: 5
:y: 55
:w: 40
:h: 30
print("h")
```
```{code-cell} python
:id: v
print("v")
```
```{output} h
:x: 55
:y: 55
:w: 40
:h: 30
```
```{code-cell} python
:id: lone
:show: none
:x: 5
:y: 15
:w: 40
:h: 25
1
```
"""


H, LONE, OUT = ".slot[data-for=h]", ".slot[data-for=lone]", ".slot[data-output=h]"


def open_page(open_deck, text=D):
    return ready(open_deck(text, **VIEW))


def executes(p):
    return [o["cell"] for o in p.ops() if o["op"] == "execute"]


def test_hidden_cell_is_faded_editable_marked_and_hints_without_an_output_box(open_deck):
    p = open_page(open_deck)
    assert (
        abs(float(css(p, H + " > .cell", "opacity")) - 0.4) < 0.01
        and css(p, H + " > .grip", "display") == "block"
        and css(p, H + " > .grip", "content", "::after") == '"hidden"'
    )
    assert (
        p.get_attribute(LONE, "data-nooutput") is not None
        and p.get_attribute(H, "data-nooutput") is None
    )  # the hint only where no Output box shows the result
    assert "hidden while presenting" in css(p, LONE, "content", "::after")
    x, y = centre(p, H + " .cm-content")
    p.mouse.click(x, y)
    p.keyboard.type("z")
    assert p.evaluate("!!document.activeElement.closest('.cm-editor')") and "z" in p.inner_text(
        H + " .cm-content"
    )
    assert (
        css(p, "#thumbs .th:first-child .tb", "display") != "none"
    )  # the panel thumbnail simply leaves it out
    assert p.errors == []


def test_appear_menu_toggles_show_code_while_presenting(open_deck, rig):
    p = open_page(open_deck)
    p.hover(H)
    x, y = centre(p, H + " .grip")
    p.mouse.click(x, y)
    p.click("#fmt [data-m=app]")
    assert "on" not in (
        p.get_attribute("#menu button:has-text('Show code')", "class") or ""
    )  # hidden = unchecked
    p.click("#menu button:has-text('Show code')")
    t = save(p, rig)
    assert ":id: h\n:show: none" not in t and ":id: lone\n:show: none" in t and ":show: none" in t
    assert p.get_attribute(H, "data-hidden") is None
    p.click("#fmt [data-m=app]")
    assert "on" in p.get_attribute("#menu button:has-text('Show code')", "class")
    p.click("#menu button:has-text('Show code')")
    assert p.get_attribute(H, "data-hidden") is not None
    p.keyboard.press("ControlOrMeta+z")
    assert p.get_attribute(H, "data-hidden") is None


def test_presenting_hides_the_cell_and_previews_leave_it_out(open_deck):
    p = open_page(open_deck)
    p.keyboard.press("f")
    p.wait_for_function("document.querySelector('.deck-root').classList.contains('presenting')")
    assert (
        css(p, H, "display") == "none"
        and css(p, LONE, "display") == "none"
        and css(p, OUT, "display") != "none"
        and p.is_visible(".slot[data-for=v]")
    )
    pp = open_presenter(
        p
    )  # the preview may redraw once the window settles: look up and check in one step, retried
    pp.wait_for_function(
        (
            "(() => { const h = document.querySelector('#pv-cur .slot[data-for=h]'), b = "
            "document.querySelector('#pv-cur .runb'); return h && b && getComputedStyle(h).display "
            "=== 'none' && getComputedStyle(b).display === 'none'; })()"
        ),
        timeout=5000,
    )
    assert p.errors == [] and pp.errors == []


def test_run_button_run_slide_in_source_order_and_run_enter_for_a_hidden_cell(open_deck):
    p = open_page(open_deck)
    connect(p)
    p.hover(OUT)
    p.wait_for_function(
        "s => getComputedStyle(document.querySelector(s)).opacity === '1'", arg=OUT + " > .runb"
    )
    assert p.evaluate(
        (
            "(s) => { const b = document.querySelector(s).getBoundingClientRect(), o = "
            "document.querySelector('.slot[data-output=h]').getBoundingClientRect(); return "
            "b.right <= o.right + 1 && b.top >= o.top - 1; }"
        ),
        OUT + " > .runb",
    )
    p.click(OUT + " > .runb")
    until(lambda: executes(p) == ["slides.h"])
    n = len(executes(p))
    p.keyboard.press("f")
    p.wait_for_function("document.querySelector('.deck-root').classList.contains('presenting')")
    until(
        lambda: len(executes(p)) > n and executes(p)[n] == "slides.h"
    )  # `:run: enter` runs the hidden cell on entering
    n = len(executes(p))
    p.hover(OUT)
    p.click(OUT + " > .runb")
    until(lambda: executes(p)[n:] == ["slides.h"])  # a click on the ▶ runs, it does not advance
    p.click(OUT, button="right")
    labels = p.eval_on_selector_all(".pmenu button", "bs => bs.map((b) => b.textContent)")
    assert "Run cell" in labels and "Clear output" in labels
    n = len(executes(p))
    p.click(".pmenu button:text-is('Run slide')")
    until(
        lambda: executes(p)[n:] == ["slides.h", "slides.v", "slides.lone"]
    )  # source order, hidden cells too
    assert p.errors == []


def test_next_preview_dims_the_highlight_lines_of_the_step_it_shows(open_deck):
    p = open_page(
        open_deck,
        (
            "# A\n```{code-cell} python\n:id: k\n:highlight: 1|2\n:x: 10\n:y: 30\n:w: 60\n:h: 40\n"
            "one\ntwo\nthree\n```\n\n---\n# B\n"
        ),
    )
    p.keyboard.press("f")
    p.wait_for_function("document.querySelector('.deck-root').classList.contains('presenting')")
    pp = open_presenter(p)
    p.keyboard.press("ArrowRight")  # step 1: line 1 lit

    def cls(w):
        return pp.evaluate(
            "w => [...document.querySelectorAll(w + ' pre.static > span')].map((s) => s.className)",
            w,
        )

    until(lambda: cls("#pv-next") == ["dim", "", "dim"])
    assert cls("#pv-cur") == ["", "dim", "dim"]  # the Next preview shows step 2: line 2 lit
