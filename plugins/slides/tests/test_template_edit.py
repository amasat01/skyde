"""Edit template: the deck's `template_<layout>` keys, drawn on the stage and written by the mode.

Oracles outside the code under test: the deck text read back from the save, the element rects the
browser reports for the stage, and the request the page posts for the .pptx export.
"""

import base64
import copy
import json
import re

from helpers import THEME, VIEW, centre, drag, export_row, ready, save, settle, stage_box, tab
from pictures import png_bytes
from test_layout_boxes import go as show
from test_layout_boxes import unit_rect

EDIT_TEMPLATE = "[data-command='slides.edit-template']"
BAR = "#tpl-bar"

# the fixture template with named text placeholders on the layouts the decks below use
SLOT = {"font": "head", "size": 40, "color": "#FFFFFF", "align": "l", "valign": "m", "bold": False}
HOUSE = copy.deepcopy(THEME)
HOUSE["layouts"]["Title and Content"]["slots"] = [
    {"name": "Slide Title", "x": 10, "y": 60, "w": 50, "h": 10, **SLOT},
    {"name": "Other Title", "x": 20, "y": 70, "w": 40, "h": 8, **SLOT},
]
HOUSE["layouts"]["Title Slide"]["slots"] = [
    {"name": "Corp_Title", "x": 5, "y": 5, **SLOT, "w": 9, "h": 9}
]

# slide 1: the default layout (its front matter is the deck's); 2: default too; 3: layout `title`
FRONT = "---\ntemplate: house.pptx\nfooter: Live code demo\n{keys}---\n"
SLIDES = "# One\n\nBody one\n\n---\n\n# Two\n\nBody two\n\n---\nlayout: title\n---\n# Three\n"
PLAIN = FRONT.format(keys="") + SLIDES
SPEC_KEYS = (
    "template_default: {title: 4 19 90 9, body: 4 31 90 55, number: hidden,"
    " title_slot: Slide Title}\n"
    "template_title: {title: 4 41 76 11, logo: 2 3 9 6, title_slot: Corp_Title}\n"
)


def open_mode(open_deck, text):
    """Open `text` on the fixture template and enter Edit template."""
    p = ready(open_deck(text, theme=HOUSE, **VIEW))
    tab(p, "design").click(EDIT_TEMPLATE)
    p.wait_for_selector(BAR, state="visible")
    return p


def go(p, n):
    """Show slide `n` (1-based) and wait for the morph to end."""
    show(p, n)
    settle(p)


def key_line(text, layout):
    """The value of the deck's `template_<layout>` key, or None."""
    m = re.search(rf"^template_{layout}: (.*)$", text, re.M)
    return m.group(1) if m else None


def drag_title(p):
    """Drag the title piece by (6, 4) percent of the stage."""
    drag(p, "#stage [data-box=title]", 6, 4)


def test_the_specs_example_front_matter_is_saved_unchanged(open_deck, rig):
    text = FRONT.format(keys=SPEC_KEYS) + SLIDES
    p = ready(open_deck(text, theme=HOUSE, **VIEW))
    assert save(p, rig) == text
    tab(p, "design").click(EDIT_TEMPLATE)  # entering and leaving the mode changes nothing
    p.keyboard.press("Escape")
    assert save(p, rig) == text and p.errors == []


def test_dragging_the_title_moves_it_on_every_slide_of_its_layout_only(open_deck, rig):
    p = open_mode(open_deck, PLAIN)
    before = unit_rect(p, "title")
    drag_title(p)
    value = key_line(save(p, rig), "default")
    assert value and value.startswith("{title: ") and "body" not in value
    # the place written is where the page draws the title now, on this slide and on the next one
    want = [float(v) for v in value.strip("{}").removeprefix("title: ").split()]
    assert abs(want[0] - before[0] - 6) < 1.1 and abs(want[1] - before[1] - 4) < 1.1
    for slide in (1, 2):
        go(p, slide)
        assert all(abs(a - b) < 0.3 for a, b in zip(unit_rect(p, "title"), want, strict=True))
    go(p, 3)  # the title layout keeps its own place
    assert unit_rect(p, "title")[1] != want[1]
    assert key_line(rig.saved[-1]["text"], "title") is None


def test_a_slides_own_boxes_win_over_the_template_edit(open_deck, rig):
    text = PLAIN.replace("---\n\n# Two", "---\nboxes: {title: 10 70 50 10}\n---\n# Two", 1)
    p = open_mode(open_deck, text)
    drag_title(p)
    go(p, 2)
    p.keyboard.press("Escape")  # the mode draws the template layer; the slide itself keeps its own
    settle(p)
    got = unit_rect(p, "title")
    assert abs(got[0] - 10) < 0.3 and abs(got[1] - 70) < 0.3


def test_delete_on_the_footer_hides_it_in_the_layout_key_and_keeps_the_footer_text(open_deck, rig):
    p = open_mode(open_deck, PLAIN)
    p.click("#stage [data-box=footer]")
    p.keyboard.press("Delete")
    text = save(p, rig)
    assert key_line(text, "default") == "{footer: hidden}"
    assert "\nfooter: Live code demo\n" in text
    go(p, 2)
    assert (
        p.evaluate("getComputedStyle(document.querySelector('#stage [data-box=footer]')).display")
        == "none"
    )
    # a hidden piece comes back from the bar
    p.click("#tpl-hidden button")
    assert key_line(save(p, rig), "default") is None


def test_double_clicking_the_footer_edits_the_decks_footer_text(open_deck, rig):
    p = open_mode(open_deck, PLAIN)
    p.dblclick("#stage [data-box=footer]")
    p.fill("textarea.inline", "Other footer")
    p.keyboard.press("Enter")
    text = save(p, rig)
    assert "\nfooter: Other footer\n" in text and "template_" not in text
    assert "Other footer" in p.inner_text("#stage [data-box=footer]")


def test_the_title_slot_picker_gives_the_title_that_slots_frame(open_deck, rig):
    p = open_mode(open_deck, PLAIN)
    p.select_option("#tpl-slot", "Slide Title")
    assert key_line(save(p, rig), "default") == "{title_slot: Slide Title}"
    got = unit_rect(p, "title")
    assert all(abs(a - b) < 0.3 for a, b in zip(got, [10, 60, 50, 10], strict=True))
    go(p, 3)  # the title layout has its own slots
    assert p.locator("#tpl-slot option").all_inner_texts()[1:] == ["Corp_Title"]


def test_undo_takes_back_one_gesture_and_escape_leaves_the_mode(open_deck, rig):
    p = open_mode(open_deck, PLAIN)
    drag_title(p)
    p.select_option("#tpl-slot", "Slide Title")
    p.keyboard.press("ControlOrMeta+z")
    value = key_line(save(p, rig), "default")
    assert value and value.startswith("{title: ") and "title_slot" not in value
    p.keyboard.press("Escape")
    assert p.locator(BAR).is_hidden()
    left = save(p, rig)
    p.keyboard.press("ControlOrMeta+z")  # outside the mode, undo never takes its edits back
    assert save(p, rig) == left


def test_the_pptx_post_carries_the_title_slot_of_each_slides_layout(open_deck):
    text = FRONT.format(keys=SPEC_KEYS) + SLIDES
    p = ready(open_deck(text, theme=HOUSE, **VIEW))
    with p.expect_request(lambda r: r.method == "POST" and "export" in r.url) as request:
        export_row(p, "pptx")
    slides = json.loads(request.value.post_data)["spec"]["slides"]
    assert [s.get("title_slot") for s in slides] == ["Slide Title", "Slide Title", "Corp_Title"]


def test_an_unknown_layout_key_and_an_invalid_member_are_kept_and_reported(open_deck, rig):
    keys = "template_nowhere: {title: 1 2 3 4}\ntemplate_default: {title: 4 19 90 9, wobble: 3}\n"
    text = FRONT.format(keys=keys) + SLIDES
    p = ready(open_deck(text, theme=HOUSE, **VIEW))
    p.wait_for_function(
        "document.querySelector('#toast')?.textContent.includes('template_nowhere: the template has"
        " no layout nowhere')"
    )
    assert "template_default: ignored wobble: 3" in p.inner_text("#toast")
    assert save(p, rig) == text


def test_the_mode_shows_the_template_layer_and_leaving_it_brings_the_slides_own_place_back(
    open_deck, rig
):
    text = PLAIN.replace("---\n\n# Two", "---\nboxes: {title: 10 70 50 10}\n---\n# Two", 1)
    p = open_mode(open_deck, text)
    go(p, 2)
    own = unit_rect(p, "title")
    assert abs(own[1] - 70) > 20  # the mode draws the title where the template puts it
    drag_title(p)
    value = key_line(save(p, rig), "default")
    assert value and value.startswith("{title: ")
    moved = unit_rect(p, "title")
    assert abs(moved[0] - own[0] - 6) < 1.1
    p.keyboard.press("Escape")
    settle(p)
    got = unit_rect(p, "title")
    assert abs(got[0] - 10) < 0.3 and abs(got[1] - 70) < 0.3


def test_the_footer_piece_of_a_deck_without_footer_text_is_typed_into(open_deck, rig):
    text = PLAIN.replace("footer: Live code demo\n", "")
    p = open_mode(open_deck, text)
    p.dblclick("#stage [data-box=footer]")
    p.fill("textarea.inline", "Typed footer")
    p.keyboard.press("Enter")
    assert "\nfooter: Typed footer\n" in save(p, rig)
    go(p, 2)
    assert "Typed footer" in p.inner_text("#stage [data-box=footer]")


def test_a_templates_logo_resized_keeps_its_pictures_proportions(open_deck, rig):
    theme = copy.deepcopy(HOUSE)
    theme["assets"] = {"base": "/plugins/slides/api/theme_asset/abc123/", "logo": "logo.png"}
    svg = (
        '<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100">'
        '<rect width="200" height="100" fill="#c00"/></svg>'
    )

    def serve(page):
        page.route(
            "**/theme_asset/abc123/logo.png*",
            lambda r: r.fulfill(body=svg, content_type="image/svg+xml"),
        )

    p = ready(open_deck(PLAIN, theme=theme, before=serve, **VIEW))
    tab(p, "design").click(EDIT_TEMPLATE)
    p.wait_for_selector("#stage [data-box=logo] img")
    handle = ".lbox[data-iid='box:logo'] > .h[data-c=se]"
    p.mouse.click(*centre(p, "#stage [data-box=logo]"))
    x, y = centre(p, handle)
    sw = stage_box(p)[2]
    p.mouse.move(x, y)
    p.mouse.down()
    p.mouse.move(x + sw * 0.05, y + 5, steps=6)
    p.mouse.up()
    assert (key_line(save(p, rig), "default") or "").startswith("{logo: ")
    drawn = p.evaluate(
        "(() => { const r = document.querySelector('#stage [data-box=logo] img')"
        ".getBoundingClientRect(); return r.width / r.height; })()"
    )
    assert abs(drawn / 2 - 1) < 0.01


def test_a_footer_size_set_in_the_pane_writes_the_layout_key_and_holds_on_every_slide(
    open_deck, rig
):
    p = open_mode(open_deck, PLAIN)
    p.mouse.click(*centre(p, "#stage [data-box=footer]"))
    p.fill("#fmt-size", "10")  # the pane shows points; the key keeps the block's unit
    p.keyboard.press("Enter")
    value = key_line(save(p, rig), "default")
    assert value and "footer_size: 20" in value
    for slide in (1, 2):
        go(p, slide)
        size = "getComputedStyle(document.querySelector('#stage [data-box=footer]')).fontSize"
        assert p.evaluate(size) == "20px"


def test_nothing_selected_shows_the_theme_settings_and_customize_opens_the_mode(open_deck, rig):
    p = ready(open_deck(PLAIN, theme=HOUSE, **VIEW))
    tab(p, "design").click("[data-command='slides.customize-theme']")
    p.wait_for_selector(BAR, state="visible")
    p.wait_for_selector("#fmt-custom .cu-swatch")
    p.click("#fmt-custom .cu-swatch[data-member=accent]")
    swatch = p.locator("#fmt-std .sw").nth(1)
    colour = swatch.get_attribute("data-c")
    swatch.click()
    assert f'theme: {{accent: "{colour}"}}' in save(p, rig)
    p.mouse.click(*centre(p, "#stage [data-box=footer]"))
    p.wait_for_selector("#fmt-custom", state="hidden")
    p.wait_for_selector("#fmt-text", state="visible")


def test_the_modes_undo_history_closes_when_the_mode_is_left(open_deck, rig):
    p = open_mode(open_deck, PLAIN)
    drag_title(p)
    p.keyboard.press("ControlOrMeta+z")
    assert key_line(save(p, rig), "default") is None  # inside the mode it takes the gesture back
    drag_title(p)
    p.keyboard.press("ControlOrMeta+z")
    p.keyboard.press("ControlOrMeta+z")  # nothing before the mode is reachable from inside it
    assert save(p, rig) == PLAIN
    drag_title(p)
    kept = save(p, rig)
    p.keyboard.press("Escape")
    p.keyboard.press("ControlOrMeta+z")
    assert save(p, rig) == kept
    tab(p, "design").click(EDIT_TEMPLATE)  # a fresh history: nothing to take back yet
    p.keyboard.press("ControlOrMeta+z")
    assert save(p, rig) == kept


# a layout with two pieces of artwork: a logo twice as wide as it is tall, and a flag
ART = "data:image/png;base64," + base64.b64encode(png_bytes(200, 100)).decode()
ARTWORK = copy.deepcopy(HOUSE)
ARTWORK["layouts"]["Title and Content"]["pictures"] = [
    {"name": "IMG Corp Logo", "x": 2, "y": 60, "w": 10, "h": 8.89, "href": ART, "ratio": 2},
    {"name": "Flags", "x": 80, "y": 60, "w": 10, "h": 8.89, "href": ART, "ratio": 2},
    # the middle half of the picture's width, shown stretched to a square frame
    {
        "name": "Window",
        "x": 40,
        "y": 60,
        "w": 10,
        "h": 17.78,
        "href": ART,
        "ratio": 1,
        "crop": [0.25, 0, 0.25, 0],
    },
]


def open_art(open_deck):
    """Open the plain deck on the theme with artwork and enter Edit template."""
    p = ready(open_deck(PLAIN, theme=ARTWORK, **VIEW))
    tab(p, "design").click(EDIT_TEMPLATE)
    p.wait_for_selector(BAR, state="visible")
    return p


def test_an_artwork_picture_is_drawn_at_the_themes_place_moves_keeps_its_ratio_and_hides(
    open_deck, rig
):
    p = open_art(open_deck)
    before = unit_rect(p, "IMG-Corp-Logo")
    assert abs(before[0] - 2) < 0.3 and abs(before[1] - 60) < 0.3
    drag(p, "#stage [data-box=IMG-Corp-Logo]", 6, 5)
    value = key_line(save(p, rig), "default")
    assert value and value.startswith("{IMG-Corp-Logo: ")
    moved = unit_rect(p, "IMG-Corp-Logo")
    assert abs(moved[0] - before[0] - 6) < 1.1 and abs(moved[1] - before[1] - 5) < 1.1
    go(p, 2)  # every slide of the layout
    assert abs(unit_rect(p, "IMG-Corp-Logo")[0] - moved[0]) < 0.3
    handle = ".lbox[data-iid='box:IMG-Corp-Logo'] > .h[data-c=se]"
    p.mouse.click(*centre(p, "#stage [data-box=IMG-Corp-Logo]"))
    x, y = centre(p, handle)
    p.mouse.move(x, y)
    p.mouse.down()
    p.mouse.move(x + stage_box(p)[2] * 0.05, y + 3, steps=6)
    p.mouse.up()
    save(p, rig)
    grown = p.evaluate(
        "(() => { const r = document.querySelector('#stage [data-box=IMG-Corp-Logo]')"
        ".getBoundingClientRect(); return r.width / r.height; })()"
    )
    assert abs(grown / 2 - 1) < 0.01 and unit_rect(p, "IMG-Corp-Logo")[2] > moved[2] + 3
    p.keyboard.press("Delete")
    value = key_line(save(p, rig), "default")
    assert value and "IMG-Corp-Logo: hidden" in value
    assert "Flags" not in value  # the other picture keeps the theme's place


def test_the_pptx_post_carries_each_slides_template_members(open_deck):
    keys = "template_default: {footer: 4 93 40 5, footer_size: 14, IMG_X: hidden}\n"
    p = ready(open_deck(FRONT.format(keys=keys) + SLIDES, theme=HOUSE, **VIEW))
    with p.expect_request(lambda r: r.method == "POST" and "export" in r.url) as request:
        export_row(p, "pptx")
    slides = json.loads(request.value.post_data)["spec"]["slides"]
    want = {"footer": [4, 93, 40, 5], "footer_size": 14, "IMG_X": "hidden"}
    assert [s["template"] for s in slides] == [want, want, {}]


def test_a_cropped_artwork_picture_shows_only_its_window(open_deck, rig):
    p = open_art(open_deck)
    frame, image = p.evaluate(
        "(() => { const u = document.querySelector('#stage [data-box=Window]');"
        " const f = u.getBoundingClientRect(), i = u.querySelector('img').getBoundingClientRect();"
        " return [[f.x, f.width], [i.x, i.width]]; })()"
    )
    # half the picture's width is cut: the picture is drawn twice as wide as the frame, shifted
    # left by a quarter of its own width, so the frame holds the middle half
    assert abs(image[1] / frame[1] - 2) < 0.01
    assert abs((frame[0] - image[0]) / image[1] - 0.25) < 0.01
    drag(p, "#stage [data-box=Window]", 4, 3)
    assert (key_line(save(p, rig), "default") or "").startswith("{Window: ")


def test_template_pieces_are_locked_outside_edit_template_and_a_double_click_opens_it(
    open_deck, rig
):
    p = ready(open_deck(PLAIN, theme=HOUSE, **VIEW))
    centre_of = centre(p, "#stage [data-box=footer]")
    p.mouse.click(*centre_of)
    assert p.locator(".slot.sel").count() == 0  # the footer is not selectable
    drag(p, "#stage [data-box=footer]", 6, 4)
    p.keyboard.press("Delete")
    assert save(p, rig) == PLAIN  # neither a drag nor Delete writes anything
    assert "template" in p.get_attribute("#stage [data-box=footer]", "title")
    p.mouse.dblclick(*centre_of)
    p.wait_for_selector(BAR, state="visible")
    p.wait_for_selector(".lbox[data-iid='box:footer'].sel")


FAMILY = "getComputedStyle(document.querySelector('#stage [data-box=footer]')).fontFamily"


def test_a_font_chosen_in_the_pane_is_written_by_name_and_drawn_on_every_slide(open_deck, rig):
    p = open_mode(open_deck, PLAIN)
    p.mouse.click(*centre(p, "#stage [data-box=footer]"))
    p.select_option(
        "#fmt-font", "var(--font-head)"
    )  # the theme's heading font, listed as a variable
    assert "footer_font: Georgia" in (key_line(save(p, rig), "default") or "")
    p.select_option("#fmt-font", "Inter")
    assert "footer_font: Inter" in (key_line(save(p, rig), "default") or "")
    for slide in (1, 2):
        go(p, slide)
        assert p.evaluate(FAMILY).startswith("Inter")


def test_align_and_valign_set_in_the_pane_are_written_and_drawn_on_every_slide(open_deck, rig):
    p = open_mode(open_deck, PLAIN)
    p.mouse.click(*centre(p, "#stage [data-box=footer]"))
    p.click("#fmt-text [data-a=align][data-v=center]")
    p.click("#fmt-text [data-a=valign][data-v=bottom]")
    value = key_line(save(p, rig), "default") or ""
    assert "footer_align: center" in value and "footer_valign: bottom" in value
    assert value.index("footer_align") < value.index("footer_valign")
    for slide in (1, 2):
        go(p, slide)
        align, justify = p.evaluate(
            "(() => { const s = getComputedStyle("
            "document.querySelector('#stage [data-box=footer]'));"
            " return [s.textAlign, s.justifyContent]; })()"
        )
        assert align == "center" and justify.endswith(
            "-end"
        )  # the engines spell it flex-end or flow-end
    p.click("#fmt-text [data-a=align][data-v=center]")  # pressed again: the template's own
    assert "footer_align" not in (key_line(save(p, rig), "default") or "")


ALIGN = "getComputedStyle(document.querySelector('#stage [data-box=title]')).textAlign"


def select_title(p):
    """Select the slide's title region outside Edit template."""
    p.mouse.click(*centre(p, "#stage [data-box=title]"))
    p.wait_for_selector(".lbox[data-iid='box:title'].sel")


def slide_aligns(p):
    """The title's text-align on slides 1, 2 and 3 in turn."""
    out = []
    for n in (1, 2, 3):
        go(p, n)
        out.append(p.evaluate(ALIGN))
    return out


def test_a_selected_title_shows_the_text_group_and_align_writes_that_slides_style_only(
    open_deck, rig
):
    p = ready(open_deck(PLAIN, theme=HOUSE, **VIEW))
    go(p, 2)
    select_title(p)
    assert p.is_visible("#fmt-text")
    p.click("#fmt-text [data-a=align][data-v=center]")
    text = save(p, rig)
    assert "\nstyle: {title_align: center}\n" in text and text.count("style:") == 1
    assert text.index("style:") > text.index("# One")  # in slide 2's own front matter
    aligns = slide_aligns(p)
    assert aligns[1] == "center" and aligns[0] != "center"  # this slide only, not its layout
    go(p, 2)
    select_title(p)
    p.click("#fmt-text [data-a=align][data-v=center]")  # pressed again: the template's own
    assert "style:" not in save(p, rig)


def test_a_font_by_name_is_written_to_the_slides_style_and_default_removes_it(open_deck, rig):
    p = ready(open_deck(PLAIN, theme=HOUSE, **VIEW))
    go(p, 2)
    select_title(p)
    p.select_option("#fmt-font", "Inter")
    assert "\nstyle: {title_font: Inter}\n" in save(p, rig)
    family = "getComputedStyle(document.querySelector('#stage [data-box=title]')).fontFamily"
    assert p.evaluate(family).startswith("Inter")
    go(p, 1)
    assert not p.evaluate(family).startswith("Inter")
    go(p, 2)
    select_title(p)
    p.select_option("#fmt-font", "")  # Theme: the template's own
    assert "style:" not in save(p, rig)


def test_a_slides_style_overrides_the_layouts_template_member_on_that_slide(open_deck, rig):
    keys = "template_default: {title_align: right}\n"
    text = (FRONT.format(keys=keys) + SLIDES).replace(
        "---\n\n# Two", "---\nstyle: {title_align: left}\n---\n# Two", 1
    )
    p = ready(open_deck(text, theme=HOUSE, **VIEW))
    assert slide_aligns(p)[:2] == ["right", "left"]
    assert save(p, rig) == text  # the style line is kept as written


def test_the_style_line_round_trips_and_a_member_that_is_no_region_style_is_kept(open_deck, rig):
    line = "style: {title_align: center, body_font: Inter, left_valign: middle, footer_size: 9}\n"
    text = FRONT.format(keys=line) + SLIDES
    p = ready(open_deck(text, theme=HOUSE, **VIEW))
    assert "slide 1 style: ignored footer_size: 9" in p.inner_text("#toast")
    assert save(p, rig) == text  # the footer member is not a region's: kept, never applied


def test_the_pptx_post_carries_the_slides_style_over_its_layouts_template(open_deck):
    keys = "template_default: {title_align: right, footer_size: 14}\n"
    text = (FRONT.format(keys=keys) + SLIDES).replace(
        "---\n\n# Two", "---\nstyle: {title_align: center}\n---\n# Two", 1
    )
    p = ready(open_deck(text, theme=HOUSE, **VIEW))
    with p.expect_request(lambda r: r.method == "POST" and "export" in r.url) as request:
        export_row(p, "pptx")
    slides = json.loads(request.value.post_data)["spec"]["slides"]
    assert [s["template"] for s in slides] == [
        {"title_align": "right", "footer_size": 14},
        {"title_align": "center", "footer_size": 14},
        {},
    ]


def set_then_default(p, rig, line_of, size_pt="30"):
    """Set the selected title's size, colour and bold in the pane, then take each back."""
    p.fill("#fmt-size", size_pt)
    p.keyboard.press("Enter")
    assert f"title_size: {int(size_pt) * 2}" in line_of(save(p, rig))
    p.click("#fmt-color")
    p.locator("#fmt-std .sw").nth(1).click()
    assert "title_color:" in line_of(save(p, rig))
    p.click("#fmt-text [data-f=bold]")
    assert "title_bold:" in line_of(save(p, rig))
    p.click("#fmt-size-default")
    assert "title_size" not in line_of(save(p, rig))
    p.click("#fmt-color")
    p.click("#fmt-auto")  # Default for a piece
    assert "title_color" not in line_of(save(p, rig))
    p.click("#fmt-text [data-f=bold]")  # pressed while set: the layer below shows again
    assert line_of(save(p, rig)) == ""


def test_size_colour_and_bold_set_on_a_slides_title_are_each_taken_back_by_default(open_deck, rig):
    p = ready(open_deck(PLAIN, theme=HOUSE, **VIEW))
    go(p, 2)
    select_title(p)
    set_then_default(p, rig, lambda text: "".join(re.findall(r"^style: .*$", text, re.M)))
    assert "style:" not in save(p, rig)  # the key goes with its last member


def test_size_colour_and_bold_set_on_a_template_piece_are_each_taken_back_by_default(
    open_deck, rig
):
    p = open_mode(open_deck, PLAIN)
    p.mouse.click(*centre(p, "#stage [data-box=title]"))
    p.wait_for_selector(".lbox[data-iid='box:title'].sel")
    set_then_default(p, rig, lambda text: key_line(text, "default") or "")
    assert "template_default" not in save(p, rig)
