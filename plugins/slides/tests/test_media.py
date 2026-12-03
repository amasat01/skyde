"""Media blocks: the newest matching image or video, persistence and insertion."""

from helpers import VIEW, connect, settle, tab, until

DECK = """---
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


def media_event(name, mtime, kind="image"):
    return {
        "ev": "media",
        "name": name,
        "url": f"/media/s/{name}?v={mtime}",
        "kind": kind,
        "size": 10,
        "mtime": mtime,
    }


def open_page(open_deck, deck=DECK, **kw):
    p = open_deck(deck, **VIEW, **kw)
    p.wait_for_selector(".slide")
    return p


def slide(p, n):
    p.evaluate(f"location.hash = '#/{n}'")
    p.wait_for_function(f"document.querySelector('#pos').textContent.startsWith('{n}/')")
    settle(p)


def test_media_block_shows_the_newest_match_image_or_video_and_persists(open_deck, rig):
    p = open_page(open_deck)
    slide(p, 2)
    p.host_event(media_event("fig1.png", 1))
    p.host_event(media_event("other.png", 9))
    p.wait_for_selector(".slot[data-media] img")
    assert "fig1.png" in p.get_attribute(
        ".slot[data-media] img", "data-url"
    ) and f"token={rig.token}" in p.get_attribute(".slot[data-media] img", "src")
    p.host_event(media_event("fig2.png", 2))
    p.wait_for_function(
        "document.querySelector('.slot[data-media] img')?.dataset.url.includes('fig2.png')"
    )
    p.host_event(media_event("fig3.png", 3, "video"))
    p.wait_for_selector(".slot[data-media] video")
    assert (
        p.evaluate(
            (
                "(() => { const v = document.querySelector('.slot[data-media] video'); return "
                "v.muted && v.loop && v.autoplay; })()"
            )
        )
        and p.locator(".slot[data-media] img").count() == 0
    )
    p.keyboard.press("ControlOrMeta+s")
    until(lambda: rig.saved)
    assert rig.saved[-1]["outputs"]["media:fig*.png"][0]["name"] == "fig3.png"
    q = open_page(
        open_deck, DECK, outputs={"media:fig*.png": [media_event("fig3.png", 3, "video")]}
    )
    slide(q, 2)
    q.wait_for_selector(".slot[data-media] video")  # cached last frame
    assert p.errors == []


def test_a_video_fades_out_at_its_edges_like_a_picture_with_a_soft_edge(open_deck, rig):
    p = open_page(open_deck)
    slide(p, 2)
    p.host_event(media_event("fig3.png", 3, "video"))
    p.wait_for_selector(".slot[data-media] video")
    mask = p.evaluate(
        "getComputedStyle(document.querySelector('.slot[data-media] video')).maskImage"
        " || getComputedStyle(document.querySelector('.slot[data-media] video'))"
        ".webkitMaskImage"
    )
    assert mask.count("linear-gradient") == 2 and "rgba(0, 0, 0, 0)" in mask  # fades on both axes


def test_a_media_blocks_own_soft_edge_and_radius_win_over_the_decks(open_deck, rig):
    deck = DECK.replace(
        "```{media} fig*.png\n", "```{media} fig*.png\n:soft: 40\n:radius: 6\n"
    ).replace("title: x", "title: x\npanel: soft=12 radius=30")
    p = open_page(open_deck, deck)
    slide(p, 2)
    p.host_event(media_event("fig3.png", 3, "video"))
    p.wait_for_selector(".slot[data-media] video")
    got = p.evaluate(
        "(() => { const s = document.querySelector('.slot[data-media]');"
        " return [s.style.getPropertyValue('--deck-panel-soft'),"
        " s.style.getPropertyValue('--deck-panel-radius')]; })()"
    )
    assert got == ["40", "6"]  # the block's own; the deck's 12 and 30 apply to blocks without


def test_inserting_a_media_block_writes_its_fence(open_deck, rig):
    r = open_page(open_deck, "# A\n")
    tab(r, "insert")
    r.click("[data-command='slides.insert-media']")
    r.wait_for_selector(".slot[data-media]")
    r.keyboard.press("ControlOrMeta+s")
    assert "```{media} *\n" in until(lambda: rig.saved)[-1]["text"]


def test_a_cells_border_can_be_a_hex_colour(open_deck):
    deck = (
        "# A\n```{code-cell} python\n:id: c\n:border: #52a8e4\n:x: 4\n:y: 22\n:w: 40\n:h: 20\n"
        "x = 1\n```\n"
    )
    p = open_page(open_deck, deck)
    got = p.evaluate(
        "getComputedStyle(document.querySelector('.slot[data-for=c]')).getPropertyValue('--cbd')"
    )
    assert got.strip().lower() == "#52a8e4"


CLEAR_DECK = DECK.replace("print(1)", "stream").replace("# Two", "# Two\n", 1)


def hello_with(*files):
    return {"ev": "hello", "state": {}, "pending": [], "media": list(files)}


def cleared_page(open_deck, rig, **kw):
    """A page showing a video in its media slot and a cell with output, then Clear all outputs."""
    p = open_page(open_deck, CLEAR_DECK, **kw)
    connect(p)
    slide(p, 2)
    p.host_event(media_event("fig3.png", 3, "video"))
    p.wait_for_selector(".slot[data-media] video")
    p.click(".cell[data-cell=c] .cm-content")
    p.keyboard.press("ControlOrMeta+Enter")
    p.wait_for_selector(".cell[data-cell=c][data-status=ok]")
    tab(p, "code")
    p.click("[data-command='slides.clear-all']")
    return p


def test_clear_all_outputs_empties_cells_media_slots_and_the_status_strip(open_deck, rig):
    p = cleared_page(open_deck, rig)
    p.wait_for_function("!document.querySelector('.slot[data-media] video')")
    assert p.inner_text(".cell[data-cell=c] .out") == ""
    assert p.get_attribute(".cell[data-cell=c]", "data-status") == "idle"
    assert p.inner_text(".cell[data-cell=c] .status") == ""
    assert p.inner_text(".cell[data-cell=c] .count") == "[ ]"


def test_the_outputs_sidecar_after_clear_all_holds_no_cell_and_no_media_entry(open_deck, rig):
    p = cleared_page(open_deck, rig)
    p.wait_for_function("!document.querySelector('.slot[data-media] video')")
    p.keyboard.press("ControlOrMeta+s")
    outputs = until(lambda: rig.saved)[-1]["outputs"]
    assert not [k for k in outputs if k != "media-cleared-through"], outputs
    assert outputs["media-cleared-through"] == 3


def test_a_reopened_deck_shows_no_cleared_media_even_when_the_host_lists_the_old_file(
    open_deck, rig
):
    p = cleared_page(open_deck, rig)
    p.wait_for_function("!document.querySelector('.slot[data-media] video')")
    p.keyboard.press("ControlOrMeta+s")
    outputs = until(lambda: rig.saved)[-1]["outputs"]
    q = open_page(open_deck, CLEAR_DECK, outputs=outputs)
    slide(q, 2)
    q.host_event(hello_with(media_event("fig3.png", 3, "video")))  # the rescan on connect
    settle(q)
    assert q.locator(".slot[data-media] video").count() == 0
    q.host_event(media_event("fig4.png", 4, "video"))  # a file made after the clear shows again
    q.wait_for_selector(".slot[data-media] video")


def test_clear_output_of_one_cell_also_resets_its_status_strip(open_deck, rig):
    p = open_page(open_deck, CLEAR_DECK)
    connect(p)
    slide(p, 2)
    p.click(".cell[data-cell=c] .cm-content")
    p.keyboard.press("ControlOrMeta+Enter")
    p.wait_for_selector(".cell[data-cell=c][data-status=ok]")
    p.click(".cell[data-cell=c] .clear")
    assert p.get_attribute(".cell[data-cell=c]", "data-status") == "idle"
    assert p.inner_text(".cell[data-cell=c] .count") == "[ ]"


def test_clear_all_writes_nothing_by_itself_and_the_next_save_writes_the_cold_outputs(
    open_deck, rig
):
    p = cleared_page(open_deck, rig)
    p.wait_for_function("!document.querySelector('.slot[data-media] video')")
    settle(p)
    assert rig.saved == []  # a run's outputs wait for a save the same way
    p.keyboard.press("ControlOrMeta+s")  # no other edit: the outputs are written regardless
    saved = until(lambda: rig.saved)[-1]
    assert saved["outputs"] == {"media-cleared-through": 3}
