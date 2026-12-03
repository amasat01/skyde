"""Tests of running cells from the page.

They cover stale badges, run-this-and-below, language kernels, compare, timeouts, plot setup and
highlighting.
"""

from helpers import VIEW, WEB, connect, ops, roundtrip, settle, tab, until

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


def test_undo_in_a_cell_never_takes_out_the_code_the_deck_gave_it(open_deck):
    p = open_deck(DECK, **VIEW)
    code = lambda: p.text_content(".cell[data-cell=a] .cm-content")  # noqa: E731
    loaded = code()
    p.click(".cell[data-cell=a] .cm-content")
    p.keyboard.press("ControlOrMeta+z")  # nothing typed yet: nothing to undo
    assert code() == loaded
    p.keyboard.press("ControlOrMeta+End")
    p.keyboard.type("  # edited")
    assert code() != loaded
    p.keyboard.press("ControlOrMeta+z")  # a real edit is undone, back to the deck's code
    until(lambda: code() == loaded)


def test_a_mouse_selection_in_a_cell_is_drawn_in_the_accent_selection_colour(open_deck):
    p = open_deck(DECK, **VIEW)
    line = p.locator(".cell[data-cell=a] .cm-line").first.bounding_box()
    p.mouse.move(line["x"] + 2, line["y"] + 4)
    p.mouse.down()
    p.mouse.move(line["x"] + 60, line["y"] + 4, steps=4)
    p.mouse.up()
    p.wait_for_selector(".cell[data-cell=a] .cm-selectionBackground")
    drawn = p.evaluate(
        "getComputedStyle(document.querySelector("
        "'.cell[data-cell=a] .cm-selectionBackground')).backgroundColor"
    )
    # the reference: the selection formula of the page's style, computed on a bare element
    expected = p.evaluate(
        """(() => {
          const probe = document.createElement("div");
          probe.style.background = "color-mix(in srgb, var(--chrome-accent) 40%, transparent)";
          document.body.append(probe);
          const colour = getComputedStyle(probe).backgroundColor;
          probe.remove();
          return colour;
        })()"""
    )
    assert drawn == expected
    # the line the cursor ends on keeps its part of the selection visible
    active = p.evaluate(
        "getComputedStyle(document.querySelector("
        "'.cell[data-cell=a] .cm-activeLine')).backgroundColor"
    )
    assert active == "rgba(0, 0, 0, 0)"


def test_stale_badge_after_edit_and_cleared_by_run(open_deck):
    p = open_deck(DECK, **VIEW)
    connect(p)
    assert p.is_hidden(
        ".cell[data-cell=a] .stale"
    )  # never run in this session: not stale (the cached state is separate)
    p.click(".cell[data-cell=a] .cm-content")
    p.keyboard.press("ControlOrMeta+Enter")
    p.wait_for_selector(".cell[data-cell=a][data-status=ok]")
    assert p.is_hidden(".cell[data-cell=a] .stale")
    p.keyboard.press("ControlOrMeta+End")
    p.keyboard.type("\nx = 2")
    p.wait_for_selector(".cell[data-cell=a] .stale", state="visible")
    p.keyboard.press("ControlOrMeta+Enter")
    p.wait_for_selector(".cell[data-cell=a] .stale", state="hidden")
    p.keyboard.press("ControlOrMeta+End")
    p.keyboard.type("\nx = 3")
    p.wait_for_selector(".cell[data-cell=a] .stale", state="visible")
    p.keyboard.press("ControlOrMeta+a")
    p.keyboard.type("x = 1\nx = 2")  # back to exactly the code that ran: not stale
    p.wait_for_selector(".cell[data-cell=a] .stale", state="hidden")


def test_a_failed_run_does_not_clear_stale(open_deck):
    p = open_deck(DECK, **VIEW)
    connect(p)
    p.click(".cell[data-cell=a] .cm-content")
    p.keyboard.press("ControlOrMeta+Enter")
    p.wait_for_selector(".cell[data-cell=a][data-status=ok]")
    p.keyboard.press("ControlOrMeta+a")
    p.keyboard.type("error")
    p.wait_for_selector(".cell[data-cell=a] .stale", state="visible")
    p.keyboard.press("ControlOrMeta+Enter")
    p.wait_for_selector(".cell[data-cell=a][data-status=error]")
    assert p.is_visible(".cell[data-cell=a] .stale")


def test_run_this_and_below_runs_in_deck_order_across_slides(open_deck, rig):
    p = open_deck(DECK, **VIEW)
    connect(p)
    p.click(".slot[data-for=b]", button="right", position={"x": 20, "y": 20})
    p.wait_for_selector("#menu button:has-text('Run this and below')")
    p.click("#menu button:has-text('Run this and below')")
    until(
        lambda: [o["cell"] for o in ops(rig, "execute")] == ["slides.b", "slides.c"], timeout=8
    )  # not "a": above it


def test_run_all_runs_every_cell_across_slides_and_the_deck_keeps_working(open_deck, rig):
    p = open_deck(DECK, **VIEW)
    connect(p)
    tab(p, "code")
    p.click("[data-command='slides.run-all']")
    until(
        lambda: (
            sorted(o["cell"] for o in ops(rig, "execute")) == ["slides.a", "slides.b", "slides.c"]
        ),
        timeout=8,
    )  # "c" sits on the slide that is not shown
    assert p.locator(".plugin-error").count() == 0 and p.locator("#viewport").count() == 1
    assert not p.errors


def test_run_all_leaves_out_a_cell_marked_run_never(open_deck, rig):
    deck = DECK.replace(":id: b\n", ":id: b\n:run: never\n")
    p = open_deck(deck, **VIEW)
    connect(p)
    tab(p, "code")
    p.click("[data-command='slides.run-all']")
    until(
        lambda: sorted(o["cell"] for o in ops(rig, "execute")) == ["slides.a", "slides.c"],
        timeout=8,
    )  # "b" shows its code and is not run
    assert not p.errors


def test_the_ribbons_restart_and_run_all_restarts_the_kernel_then_runs_every_cell(open_deck, rig):
    p = open_deck(DECK, **VIEW)
    connect(p)
    tab(p, "code")
    p.click("[data-command='slides.restart-run-all']")
    until(lambda: len(ops(rig, "restart")) == 1, timeout=8)
    until(lambda: len(ops(rig, "execute")) >= 3, timeout=15)
    ran = [o["op"] for o in rig.ops if o["op"] in ("restart", "execute")]
    assert ran.index("restart") < ran.index("execute")  # the run waited for the new kernel


def test_the_ribbons_clear_all_outputs_empties_every_cell_without_touching_the_kernel(
    open_deck, rig
):
    p = open_deck("# One\n" + CELL % "stream", **VIEW)  # a cell that prints
    connect(p)
    tab(p, "code")
    p.click("[data-command='slides.run-all']")
    p.wait_for_function("[...document.querySelectorAll('.cell .out')].some((o) => o.textContent)")
    p.click("[data-command='slides.clear-all']")
    p.wait_for_function("[...document.querySelectorAll('.cell .out')].every((o) => !o.textContent)")
    assert not ops(rig, "restart")


def test_connect_sends_env_file_from_the_deck(open_deck, rig):
    p = open_deck(DECK, **VIEW)
    connect(p)
    assert ops(rig, "connect")[-1]["target"]["env_file"] == ".env"


CELL = "```{code-cell} python\n:id: c\n:x: 5\n:y: 40\n:w: 50\n:h: 40\n%s\n```\n"


def test_compare_toggle_shows_the_previous_run_above_the_new_one(open_deck):
    p = open_deck("# One\n" + CELL % "stream", **VIEW)
    connect(p)
    p.click(".cell .cm-content")
    p.keyboard.press("ControlOrMeta+Enter")
    p.wait_for_selector(".cell[data-status=ok]")
    assert p.is_disabled(".cell .cmp")
    p.keyboard.press("ControlOrMeta+a")
    p.keyboard.type("html")
    p.keyboard.press("ControlOrMeta+Enter")
    p.wait_for_function("document.querySelector('.cell .out #x')")
    p.wait_for_function("!document.querySelector('.cell .cmp')?.disabled")
    p.click(".cell .cmp")
    assert (
        p.get_attribute(".cell .cmp", "aria-pressed") == "true"
        and "hello red" in p.inner_text(".cmp-prev")
        and "Previous run" in p.inner_text(".cmp-prev")
    )
    p.click(".cell .cm-content")
    p.keyboard.press(
        "ControlOrMeta+Enter"
    )  # run 3 with the toggle on: run 2's output becomes the previous one
    p.wait_for_function("document.querySelector('.cmp-prev #x, .cmp-prev b')")
    assert "hello red" not in p.inner_text(".cmp-prev")
    p.click(".cell .cmp")
    assert p.locator(".cmp-prev").count() == 0


def test_other_language_cells_send_their_language_on_run_and_stop(open_deck, rig):
    p = open_deck(
        "# One\n" + (CELL % "ticker").replace("{code-cell} python", "{code-cell} r"), **VIEW
    )
    connect(p)
    p.click(".cell .cm-content")
    p.keyboard.press("ControlOrMeta+Enter")
    until(lambda: ops(rig, "execute"))
    assert ops(rig, "execute")[0]["lang"] == "r"
    p.wait_for_selector(".cell[data-status=running]")
    p.click(".cell .stop")
    until(lambda: ops(rig, "interrupt"))
    assert ops(rig, "interrupt")[0] == {"op": "interrupt", "lang": "r"}


def test_python_cells_send_no_language_key(open_deck, rig):
    q = open_deck("# One\n" + CELL % "1", **VIEW)
    connect(q)
    q.click(".cell .cm-content")
    q.keyboard.press("ControlOrMeta+Enter")
    until(lambda: ops(rig, "execute"))
    assert "lang" not in ops(rig, "execute")[0]


def test_last_run_badge_does_not_cover_the_cached_output(open_deck):
    out = [
        {
            "ev": "output",
            "cell": "c",
            "type": "stream",
            "content": {"name": "stdout", "text": "first line of output\n"},
            "ts": 1731700000000,
        }
    ]
    p = open_deck("# One\n" + CELL % "print(1)", outputs={"c": out}, **VIEW)
    p.wait_for_selector(".cell .badge:not([hidden])")
    b = p.locator(".cell .badge").bounding_box()
    o = p.evaluate(
        (
            "(() => { const r = document.createRange(); "
            "r.selectNodeContents(document.querySelector('.cell .out pre')); const b = "
            "r.getBoundingClientRect(); return { x: b.x, y: b.y, width: b.width, height: b.height "
            "}; })()"
        )
    )  # the text, not the full-width block
    assert not (
        b["x"] < o["x"] + o["width"]
        and b["x"] + b["width"] > o["x"]
        and b["y"] < o["y"] + o["height"]
        and b["y"] + b["height"] > o["y"]
    ), (b, o)


def test_non_python_cells_are_highlighted_by_their_language(open_deck):
    deck = (
        "# One\n```{code-cell} r\n:id: a\n:x: 5\n:y: 10\n:w: 40\n:h: 20\nf <- function(x) if (x > "
        "1) 'yes' else 'no'\n```\n```{code-cell} bash\n:id: b\n:x: 5\n:y: 40\n:w: 40\n:h: 20\nfor "
        'f in *.txt; do echo "$f"; done\n```\n```{code-cell} julia\n:id: c\n:x: 5\n:y: 65\n:w: '
        "40\n:h: 20\nfunction add(a, b) return a + b end\n```\n"
    )
    p = open_deck(deck, **VIEW)

    def colors(cid):
        return p.evaluate(
            (
                "id => { const line = document.querySelector(`.cell[data-cell=${id}] .cm-line`); "
                "const base = getComputedStyle(line).color; return [...new "
                "Set([...line.querySelectorAll('span')].map((s) => "
                "getComputedStyle(s).color))].filter((c) => c !== base).length; }"
            ),
            cid,
        )

    assert (
        p.get_attribute(".cell[data-cell=a]", "data-lang") == "r"
        and p.get_attribute(".cell[data-cell=c]", "data-lang") == "julia"
    )
    for cid in "abc":
        assert colors(cid) >= 1, cid  # keywords / strings carry the theme's highlight colours
    assert p.errors == []


PLOT_DECK = """---
title: x
---
# One
```{terminal}
:x: 10
:y: 40
:w: 80
:h: 40
```

---

# Two
```{media} fig*.png
:x: 10
:y: 30
:w: 40
:h: 40
```
```{code-cell} python
:id: c
:timeout: 5
:x: 55
:y: 30
:w: 40
:h: 30
print(1)
```
"""


def open_page(open_deck, deck=PLOT_DECK, **kw):
    p = open_deck(deck, **VIEW, **kw)
    p.wait_for_selector(".slide")
    return p


def slide(p, n):
    p.evaluate(f"location.hash = '#/{n}'")
    p.wait_for_function(f"document.querySelector('#pos').textContent.startsWith('{n}/')")
    settle(p)


def test_cell_timeout_option_is_sent_and_reported(open_deck, rig):
    p = open_page(open_deck)
    slide(p, 2)
    connect(p)
    p.click(".slot[data-for=c] .run")
    until(lambda: p.sent("execute"))
    assert p.sent("execute")[0]["timeout"] == 5
    until(lambda: [e for e in rig.events if e["ev"] == "done"])  # the real run ends first
    p.host_event({"ev": "done", "cell": "slides.c", "status": "timeout", "count": None, "ms": 5000})
    p.wait_for_function(
        "document.querySelector('.cell .status')?.textContent === 'Stopped after 5 s'"
    )


def test_plot_theming_setup_is_sent_once_per_ready_kernel(open_deck):
    t = {
        **WEB,
        "tokens": {
            **WEB["tokens"],
            "--fg": "#112233",
            "--bg": "#ffffff",
            "--accent1": "#aa0000",
            "--accent2": "#00aa00",
        },
    }
    p = open_page(open_deck, "# A\n", theme=t)
    connect(p)
    until(lambda: p.sent("setup"))
    code = p.sent("setup")[0]["code"]
    assert (
        "import matplotlib" in code
        and "#112233" in code
        and '["#aa0000","#00aa00"]' in code
        and "except ImportError" in code
        and "none" in code
    )
    assert len(p.sent("setup")) == 1


def test_the_decks_panel_numbers_reach_the_kernel_over_the_templates(open_deck):
    t = {**WEB, "tokens": {**WEB["tokens"], "--panel-opacity": "88", "--panel-radius": "10"}}
    p = open_page(open_deck, "---\npanel: opacity=97 soft=12\n---\n# A\n", theme=t)
    connect(p)
    until(lambda: p.sent("setup"))
    code = p.sent("setup")[-1]["code"]
    # the deck's numbers over the template's, the template's over the defaults
    assert '{\\"opacity\\":97,\\"radius\\":10,\\"soft\\":12}' in code


def png(width, height):
    """A valid solid PNG of the given size, base64 (the zlib and chunk layout of the PNG spec)."""
    import base64
    import struct
    import zlib

    def chunk(kind, body):
        crc = zlib.crc32(kind + body)
        return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", crc)

    rows = b"".join(b"\x00" + b"\x40" * width for _ in range(height))
    head = struct.pack(">IIBBBBB", width, height, 8, 0, 0, 0, 0)
    raw = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", head) + chunk(b"IDAT", zlib.compress(rows))
    return base64.b64encode(raw + chunk(b"IEND", b"")).decode()


def test_two_pictures_in_an_output_box_both_fit_inside_it(open_deck):
    shot = {
        "ev": "output",
        "cell": "c",
        "type": "display_data",
        "content": {"data": {"image/png": png(1400, 700)}},
        "ts": 1731700000000,
    }
    deck = (
        "# One\n```{code-cell} python\n:id: c\n:show: code\n:x: 4\n:y: 22\n"
        ":w: 45\n:h: 20\nx = 1\n```\n"
        "```{output} c\n:x: 54\n:y: 22\n:w: 42\n:h: 50\n```\n"
    )
    p = open_deck(deck, outputs={"c": [shot, {**shot, "ts": 1731700000001}]}, **VIEW)
    p.wait_for_function("document.querySelectorAll('.slot[data-output] .out img').length === 2")
    p.wait_for_function("[...document.images].every((i) => i.complete)")
    box = p.locator(".slot[data-output]").bounding_box()
    pics = [p.locator(".slot[data-output] .out img").nth(i).bounding_box() for i in (0, 1)]
    for r in pics:  # each picture lies inside the box, top to bottom
        assert r["y"] >= box["y"] - 1 and r["y"] + r["height"] <= box["y"] + box["height"] + 1
    assert pics[0]["y"] + pics[0]["height"] <= pics[1]["y"] + 1  # one above the other, no overlap


def test_plots_default_sends_no_setup(open_deck):
    q = open_page(open_deck, "---\nplots: default\n---\n# A\n")
    connect(q)
    roundtrip(q)  # a setup op would have been sent before this one
    assert q.sent("setup") == []


NEVER_DECK = """# One
```{code-cell} python
:id: n
:run: never
:x: 5
:y: 10
:w: 40
:h: 30
print("shown only")
```
```{output} n
:x: 50
:y: 10
:w: 40
:h: 30
```
```{code-cell} python
:id: m
:x: 5
:y: 50
:w: 40
:h: 30
y = 2
```
"""
NEVER_OUT = [
    {
        "ev": "output",
        "cell": "n",
        "type": "stream",
        "content": {"name": "stdout", "text": "saved line\n"},
        "ts": 1731700000000,
    }
]


def executed(rig):
    return [o["cell"] for o in ops(rig, "execute")]


def test_a_run_never_cell_has_no_run_button_and_its_run_keys_send_nothing(open_deck, rig):
    p = open_deck(NEVER_DECK, **VIEW)
    connect(p)
    assert p.is_hidden(".cell[data-cell=n] .run") and p.is_visible(".cell[data-cell=m] .run")
    p.click(".cell[data-cell=n] .cm-content")
    for keys in ("ControlOrMeta+Enter", "Shift+Enter"):
        p.keyboard.press(keys)
    p.click(".cell[data-cell=m] .cm-content")
    p.keyboard.press("ControlOrMeta+Enter")  # the reference: a cell that runs does send
    until(lambda: executed(rig) == ["slides.m"])
    assert p.locator(".cell[data-cell=n][data-status=idle]").count() == 1


def test_a_run_never_cell_says_not_run_live_and_a_runnable_cell_does_not(open_deck):
    p = open_deck(NEVER_DECK, **VIEW)
    assert p.is_visible(".cell[data-cell=n] .never")
    assert p.inner_text(".cell[data-cell=n] .never") == "Not run live"
    assert p.is_hidden(".cell[data-cell=m] .never")


def test_a_run_never_cell_shows_its_saved_output_and_still_does_not_run(open_deck, rig):
    p = open_deck(NEVER_DECK, outputs={"n": NEVER_OUT}, **VIEW)
    connect(p)
    p.wait_for_selector(".cell[data-cell=n] .badge:not([hidden])")
    assert "saved line" in p.inner_text(".slot[data-output=n]")
    assert not p.is_visible(".slot[data-output=n] > .runb")
    assert executed(rig) == []


def test_run_this_and_below_passes_over_a_run_never_cell_and_the_menu_does_not_offer_it(
    open_deck, rig
):
    p = open_deck(NEVER_DECK, **VIEW)
    connect(p)
    p.click(".slot[data-for=n]", button="right", position={"x": 20, "y": 20})
    p.wait_for_selector("#menu button:has-text('Clear output')")
    shown = p.eval_on_selector_all("#menu button", "bs => bs.map((b) => b.textContent)")
    assert not any(t.startswith("Run") for t in shown), shown
    p.keyboard.press("Escape")
    p.click(".slot[data-for=m]", button="right", position={"x": 20, "y": 20})
    p.wait_for_selector("#menu button:has-text('Run this and below')")
    assert "Run" in p.eval_on_selector_all("#menu button", "bs => bs.map((b) => b.textContent)")


def test_run_this_and_below_from_above_a_run_never_cell_continues_past_it(open_deck, rig):
    deck = NEVER_DECK.replace(":id: m", ":id: m\n:x: 5").replace(
        "# One\n", "# One\n```{code-cell} python\n:id: a\n1\n```\n"
    )
    p = open_deck(deck, **VIEW)
    connect(p)
    p.click(".slot[data-for=a]", button="right", position={"x": 20, "y": 20})
    p.click("#menu button:has-text('Run this and below')")
    until(lambda: executed(rig) == ["slides.a", "slides.m"], timeout=8)


def test_a_run_never_cell_shows_its_label_and_saved_output_on_stage_without_running(open_deck, rig):
    p = open_deck(NEVER_DECK, outputs={"n": NEVER_OUT}, **VIEW)
    connect(p)
    p.evaluate("window.__skydeTest.present()")
    p.wait_for_function("document.querySelector('.deck-root').classList.contains('presenting')")
    p.wait_for_selector(".cell[data-cell=n] .never", state="visible")  # the label shows on stage
    assert executed(rig) == []
    assert "saved line" in p.inner_text(".slot[data-output=n]")


def test_presenting_offers_no_run_for_a_run_never_cell_or_its_output_box(open_deck, rig):
    p = open_deck(NEVER_DECK, outputs={"n": NEVER_OUT}, **VIEW)
    connect(p)
    p.evaluate("window.__skydeTest.present()")
    p.wait_for_function("document.querySelector('.deck-root').classList.contains('presenting')")
    p.hover(".slot[data-output=n]")
    assert not p.is_visible(".slot[data-output=n] > .runb")
    for target in (".slot[data-output=n]", ".cell[data-cell=n]"):
        p.click(target, button="right")
        labels = p.eval_on_selector_all(".pmenu button", "bs => bs.map((b) => b.textContent)")
        assert "Clear output" in labels and "Run cell" not in labels, labels
        p.keyboard.press("Escape")
    assert executed(rig) == []
