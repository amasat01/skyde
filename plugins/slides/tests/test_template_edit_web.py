"""Edit template and the layout boxes on a web theme: the site's own markup carries the pieces.

Oracles outside the code under test: the deck text read back from the save, and the rects of the
stage's elements as the browser reports them.
"""

import copy

import pytest
from helpers import VIEW, centre, drag, ready, save, settle, tab, until
from pictures import png_bytes
from test_layout_boxes import unit_rect
from test_native import CSS, THEME
from test_template_edit import BAR, EDIT_TEMPLATE, key_line

# the web theme of test_native, its layouts given the way the importer lists them
WEB = copy.deepcopy(THEME)
BOX = {"font": "body", "size": 20, "color": "#000000", "align": "l", "valign": "t", "bold": False}
WEB["layouts"] = {
    name: {
        "type": "obj",
        "background": "",
        "boxes": {
            "title": {"x": 6, "y": 10, "w": 88, "h": 12, **BOX},
            "logo": {"x": 2, "y": 2, "w": 10, "h": 8.89, **BOX},  # twice as wide as it is tall
        },
    }
    for name in ("title", "default")
}
WEB["aliases"] = {"title": "title", "default": "default"}
LOGO = png_bytes(200, 100)  # twice as wide as it is tall
DECK = "---\ntemplate: site\nfooter: Web footer\n---\n# One\n\nBody one\n\n---\n# Two\n\nBody two\n"


def open_web(open_deck, text=DECK, theme=WEB, css=CSS, view=VIEW):
    """Open `text` on a web theme (the one of test_native), its stylesheet and logo served."""

    def serve(pg):
        pg.route(
            "**/theme_asset/abc123/native.css*",
            lambda r: r.fulfill(body=css, content_type="text/css"),
        )
        pg.route(
            "**/theme_asset/abc123/logo*.png*",
            lambda r: r.fulfill(body=LOGO, content_type="image/png"),
        )

    p = ready(open_deck(text, theme=theme, before=serve, **view))
    p.wait_for_selector("#stage .docs-native" if "native" in (theme or {}) else "#stage .slide")
    p.wait_for_function("document.querySelector('#stage img')?.naturalWidth > 0")
    return p


def enter_mode(p):
    """Enter Edit template."""
    tab(p, "design").click(EDIT_TEMPLATE)
    p.wait_for_selector(BAR, state="visible")
    settle(p)


def ratio(p):
    """The width / height of the logo as drawn, and of the picture itself."""
    return p.evaluate(
        "(() => { const u = document.querySelector('#stage [data-box=logo]');"
        " const i = u.matches('img') ? u : u.querySelector('img');"
        " const r = i.getBoundingClientRect();"
        " return [r.width / r.height, i.naturalWidth / i.naturalHeight]; })()"
    )


def test_the_title_of_a_web_slide_drags_in_normal_editing_and_writes_boxes(open_deck, rig):
    p = open_web(open_deck)
    before = unit_rect(p, "title")
    drag(p, "#stage [data-box=title]", 6, 4)
    text = save(p, rig)
    assert "\nboxes: {title: " in text and "template_" not in text
    moved = unit_rect(p, "title")
    assert abs(moved[0] - before[0] - 6) < 1.1 and abs(moved[1] - before[1] - 4) < 1.1


def test_the_title_of_a_web_slide_drags_in_edit_template_and_writes_the_layout_key(open_deck, rig):
    p = open_web(open_deck)
    enter_mode(p)
    before = unit_rect(p, "title")
    drag(p, "#stage [data-box=title]", 6, 4)
    text = save(p, rig)
    assert (
        key_line(
            text,
            "default",
        )
        and "boxes:" not in text
    )
    moved = unit_rect(p, "title")
    assert abs(moved[0] - before[0] - 6) < 1.1 and abs(moved[1] - before[1] - 4) < 1.1


def test_the_site_logo_moves_and_resizes_keeping_its_pictures_proportions(open_deck, rig):
    p = open_web(open_deck)
    enter_mode(p)
    before = unit_rect(p, "logo")
    drag(p, "#stage [data-box=logo]", 8, 20)
    value = key_line(save(p, rig), "default")
    assert value and value.startswith("{logo: ")
    moved = unit_rect(p, "logo")
    assert abs(moved[0] - before[0] - 8) < 1.1 and abs(moved[1] - before[1] - 20) < 1.1
    # the corner handle grows it; its width and height stay the picture's own ratio
    handle = ".lbox[data-iid='box:logo'] > .h[data-c=se]"
    gx, gy = centre(p, handle)
    sw = p.evaluate("document.querySelector('#stage').getBoundingClientRect().width")
    p.mouse.move(gx, gy)
    p.mouse.down()
    p.mouse.move(gx + sw * 0.1, gy, steps=6)
    p.mouse.up()
    save(p, rig)
    drawn, natural = ratio(p)
    assert abs(drawn / natural - 1) < 0.01
    assert unit_rect(p, "logo")[2] > moved[2] + 5


def test_logo_hidden_hides_the_site_logo_and_the_bar_brings_it_back(open_deck, rig):
    p = open_web(open_deck)
    enter_mode(p)
    p.click("#stage [data-box=logo]")
    p.keyboard.press("Delete")
    assert key_line(save(p, rig), "default") == "{logo: hidden}"
    assert (
        p.evaluate("getComputedStyle(document.querySelector('#stage [data-box=logo]')).display")
        == "none"
    )
    p.click("#tpl-hidden button")
    assert key_line(save(p, rig), "default") is None


def test_the_footer_of_a_web_slide_hides_and_edits_as_on_a_powerpoint_theme(open_deck, rig):
    p = open_web(open_deck)
    enter_mode(p)
    p.dblclick("#stage [data-box=footer]")
    p.fill("textarea.inline", "Other footer")
    p.keyboard.press("Enter")
    assert "\nfooter: Other footer\n" in save(p, rig)
    p.keyboard.press("Delete")  # the footer is still the selected piece
    assert key_line(save(p, rig), "default") == "{footer: hidden}"


def test_a_two_column_slide_builds_on_a_web_theme(open_deck):
    # a column region has no title: the slide still builds, with no page error
    deck = (
        DECK + "\n---\nlayout: two-cols\n---\n# Cols\n::left::\nLeft text\n::right::\nRight text\n"
    )
    p = open_web(open_deck, deck)
    p.keyboard.press("End")
    p.wait_for_function("document.querySelector('#stage')?.textContent.includes('Right text')")
    assert p.errors == []


# the theme's own logo, 8 % of the stage wide and as tall as the picture's 2:1 ratio makes it
LOGO_BOX = {"x": 2, "y": 1.5, "w": 8, "h": 8 * 16 / 9 / 2}


def logo_theme(native):
    """A web theme whose layouts carry a `logo` box and whose site header has no picture."""
    theme = copy.deepcopy(WEB)
    for layout in theme["layouts"].values():
        layout["boxes"]["logo"] = LOGO_BOX
    if native:
        theme["native"]["header"] = '<header class="bar"><span>FX</span></header>'
    else:
        del theme["native"]
    return theme


def test_a_native_slide_with_no_header_picture_draws_the_theme_logo_as_the_piece(open_deck, rig):
    p = open_web(open_deck, theme=logo_theme(native=True))
    assert p.locator("#stage .slide img").count() == 1  # one logo, never two
    rect = unit_rect(p, "logo")
    assert all(abs(a - b) < 0.5 for a, b in zip(rect, LOGO_BOX.values(), strict=True))
    enter_mode(p)
    drag(p, "#stage [data-box=logo]", 8, 20)
    assert (key_line(save(p, rig), "default") or "").startswith("{logo: ")
    moved = unit_rect(p, "logo")
    assert abs(moved[0] - rect[0] - 8) < 1.1 and abs(moved[1] - rect[1] - 20) < 1.1
    drawn, natural = ratio(p)
    assert abs(drawn / natural - 1) < 0.01


def test_a_layout_logo_box_holds_the_theme_logo_that_moves_hides_and_keeps_its_ratio(
    open_deck, rig
):
    p = open_web(open_deck, theme=logo_theme(native=False))
    assert p.locator("#stage .slide img").count() == 1
    before = unit_rect(p, "logo")
    assert all(abs(a - b) < 0.5 for a, b in zip(before, LOGO_BOX.values(), strict=True))
    enter_mode(p)
    drag(p, "#stage [data-box=logo]", 6, 10)
    assert (key_line(save(p, rig), "default") or "").startswith("{logo: ")
    handle = ".lbox[data-iid='box:logo'] > .h[data-c=se]"
    gx, gy = centre(p, handle)
    sw = p.evaluate("document.querySelector('#stage').getBoundingClientRect().width")
    p.mouse.move(gx, gy)
    p.mouse.down()
    p.mouse.move(gx + sw * 0.05, gy, steps=6)
    p.mouse.up()
    drawn, natural = ratio(p)
    assert abs(drawn / natural - 1) < 0.01
    p.click("#stage [data-box=logo]")
    p.keyboard.press("Delete")
    assert "logo: hidden" in (key_line(save(p, rig), "default") or "")


REBUILD = "[data-command='slides.rebuild-template']"


def logo_src(p):
    """The address of the one logo picture on the stage."""
    return p.get_attribute("#stage .slide img", "src")


def test_a_site_with_a_header_picture_shows_one_logo(open_deck):
    p = open_web(open_deck)
    assert p.locator("#stage .slide img").count() == 1


def test_rebuild_template_asks_for_a_fresh_build_and_a_failed_one_keeps_the_theme(open_deck, rig):
    p = open_web(open_deck, theme=logo_theme(native=False))
    assert "/logo.png" in logo_src(p) and rig.theme_calls[0]["rebuild"] is False
    # the site's logo changed: the rebuild brings the new asset
    changed = logo_theme(native=False)
    changed["assets"]["logo"] = "logo2.png"
    rig.extra = {"theme": changed}
    tab(p, "design").click(REBUILD)
    until(lambda: rig.theme_calls[-1].get("rebuild") is True)
    p.wait_for_function("document.querySelector('#stage .slide img')?.src.includes('/logo2.png')")
    # a rebuild that fails says why and leaves the theme in use
    rig.extra = {"theme_error": "the site did not answer"}
    tab(p, "design").click(REBUILD)
    p.wait_for_selector("#toast.err:has-text('the current one stays')")
    assert "the site did not answer" in p.inner_text("#toast") and "/logo2.png" in logo_src(p)


SITE_URL = "https://docs.example.test/"
TOAST = "#toast"


def open_site(open_deck, rig, check):
    """Open a deck on the web template SITE_URL (its logo `logo.png`).

    The freshness check of its site answers `check`.
    """
    rig.themes = {SITE_URL: logo_theme(native=False)}
    rig.check_reply = check
    rig.cached = True  # a theme the cache answered is what gets checked
    p = open_web(open_deck, f"---\ntemplate: {SITE_URL}\n---\n# One\n", theme=None)
    return p


def test_a_changed_site_is_applied_after_the_cached_theme_and_says_so(open_deck, rig):
    changed = logo_theme(native=False)
    changed["assets"]["logo"] = "logo2.png"
    p = open_site(open_deck, rig, {"changed": True, "theme": changed})
    p.wait_for_function("document.querySelector('#stage .slide img')?.src.includes('/logo2.png')")
    p.wait_for_selector(f"{TOAST}:has-text('Template updated from docs.example.test')")
    # one theme load (the cached one) and one check, which carried the deck's template and mode
    assert len(rig.theme_calls) == 1 and [c["template"] for c in rig.checks] == [SITE_URL]


@pytest.mark.parametrize(
    "reply", [{"changed": False}, {"changed": False, "offline": "the site could not be read"}]
)
def test_an_unchanged_or_unreachable_site_changes_nothing_and_says_nothing(open_deck, rig, reply):
    p = open_site(open_deck, rig, reply)
    until(lambda: rig.checks)
    settle(p)
    assert "/logo.png" in logo_src(p) and p.inner_text(TOAST).strip() == ""
    assert len(rig.checks) == 1 and len(rig.theme_calls) == 1


def test_a_template_that_is_not_a_web_address_is_not_checked(open_deck, rig):
    p = open_web(open_deck, theme=logo_theme(native=False))
    settle(p)
    assert rig.checks == []


def test_a_theme_that_was_just_built_is_not_checked_and_a_cached_one_is(open_deck, rig):
    rig.themes = {SITE_URL: logo_theme(native=False)}
    deck = f"---\ntemplate: {SITE_URL}\n---\n# One\n"
    p = open_web(open_deck, deck, theme=None)
    settle(p)
    assert rig.checks == []  # the first build is as fresh as the site
    rig.cached = True
    p.reload()
    p.wait_for_selector("#stage .slide")
    until(lambda: len(rig.checks) == 1)  # a load the cache answered asks whether the site changed


# the site's own stylesheet sizes the page against the window, as Sphinx themes do
TALL_CSS = CSS + " .docs-native { min-height: 100vh; }"
# the same site with no picture in its header: the theme's logo is drawn as the piece
NO_PICTURE = copy.deepcopy(WEB)
NO_PICTURE["native"]["header"] = '<header class="bar"><span>FX</span></header>'
GENERATED = copy.deepcopy(NO_PICTURE)
del GENERATED["native"]
SIZED = "---\ntemplate: site\ntheme: {logo_size: 60}\n---\n# One\n\nBody\n"
PLACED = "---\ntemplate: site\n---\n# One\n\n---\nboxes: {logo: 10 30 20 17.78}\n---\n# Two\n"


def logo_drawn_ratio(p):
    """The drawn width over height of the logo picture."""
    return p.evaluate(
        "(() => { const u = document.querySelector('#stage [data-box=logo]');"
        " const r = (u.matches('img') ? u : u.querySelector('img')).getBoundingClientRect();"
        " return r.width / r.height; })()"
    )


@pytest.mark.parametrize("height", [1080, 900])
def test_the_site_roots_height_is_the_slides_whatever_the_window_and_the_logo_is_not_squeezed(
    open_deck, height
):
    view = {"viewport": {"width": 1920, "height": height}}
    p = open_web(open_deck, PLACED, css=TALL_CSS, view=view)
    p.click("#thumbs .th:nth-child(2)")
    p.wait_for_function("document.querySelector('#pos')?.textContent.startsWith('2/')")
    settle(p)
    heights = p.evaluate(
        "[...document.querySelectorAll('#stage .docs-native, #stage .slide')]"
        ".map((e) => e.getBoundingClientRect().height)"
    )
    assert abs(heights[0] - heights[1]) < 1  # the root is the slide's box
    assert abs(logo_drawn_ratio(p) / 2 - 1) < 0.01  # the picture is twice as wide as it is tall


@pytest.mark.parametrize("theme", [NO_PICTURE, GENERATED], ids=["site-flow", "generated"])
def test_logo_size_scales_the_default_frame_and_a_move_keeps_the_size(open_deck, rig, theme):
    plain = open_web(open_deck, SIZED.replace("theme: {logo_size: 60}\n", ""), theme)
    full = unit_rect(plain, "logo")[2]
    p = open_web(open_deck, SIZED, theme)
    assert abs(unit_rect(p, "logo")[2] / full - 0.6) < 0.01  # the size is the frame's, not a shrink
    enter_mode(p)
    first = unit_rect(p, "logo")
    for dx, dy in [(50, 0), (0, 50), (-50, -50)]:
        x, y = centre(p, "#stage [data-box=logo]")
        p.mouse.move(x, y)
        p.mouse.down()
        p.mouse.move(x + dx, y + dy, steps=6)
        p.mouse.up()
        settle(p)
        now = unit_rect(p, "logo")
        assert abs(now[2] - first[2]) < 0.1 and abs(now[3] - first[3]) < 0.1


def test_a_title_slide_has_the_logo_piece_and_edit_template_hides_it_there_only(open_deck, rig):
    text = "---\ntemplate: site\nlayout: title\n---\n# One\n\n---\n# Two\n"
    p = open_web(open_deck, text, NO_PICTURE)
    enter_mode(p)
    assert p.locator("#stage [data-box=logo]").count() == 1
    p.mouse.click(*centre(p, "#stage [data-box=logo]"))
    p.keyboard.press("Delete")
    assert key_line(save(p, rig), "title") == "{logo: hidden}"
    p.click("#thumbs .th:nth-child(2)")
    p.wait_for_function("document.querySelector('#pos')?.textContent.startsWith('2/')")
    settle(p)
    assert (
        p.evaluate("getComputedStyle(document.querySelector('#stage [data-box=logo]')).display")
        != "none"
    )


def test_copy_on_the_selected_logo_puts_the_picture_on_the_clipboard_as_a_png(open_deck):
    p = open_web(open_deck, SIZED, NO_PICTURE)
    # the page's clipboard writes are recorded: WebKit has no permission to read them back
    p.evaluate(
        "(() => { window.copied = [];"
        " navigator.clipboard.write = async (items) => {"
        "   for (const item of items) for (const t of item.types) {"
        "     const bmp = await createImageBitmap(await item.getType(t));"
        "     window.copied.push([t, bmp.width, bmp.height]); } }; })()"
    )
    enter_mode(p)
    p.mouse.click(*centre(p, "#stage [data-box=logo]"))
    p.keyboard.press("ControlOrMeta+c")
    p.wait_for_function("window.copied.length")
    assert p.evaluate("window.copied") == [["image/png", 200, 100]]  # the picture's natural size


def test_a_font_and_an_alignment_set_on_a_web_slides_footer_are_drawn(open_deck, rig):
    p = open_web(open_deck)
    enter_mode(p)
    p.mouse.click(*centre(p, "#stage [data-box=footer]"))
    p.select_option("#fmt-font", "var(--font)")  # the theme's body font
    p.click("#fmt-text [data-a=align][data-v=right]")
    value = key_line(save(p, rig), "default") or ""
    assert "footer_font: Webbody" in value and "footer_align: right" in value
    style = "getComputedStyle(document.querySelector('#stage [data-box=footer]'))"
    assert p.evaluate(f"[{style}.fontFamily, {style}.textAlign]") == [
        "Webbody, sans-serif",
        "right",
    ]


def test_a_web_slides_style_key_aligns_its_title_on_that_slide_only(open_deck, rig):
    p = open_web(open_deck)
    p.click("#thumbs .th:nth-child(2)")
    p.wait_for_function("document.querySelector('#pos')?.textContent.startsWith('2/')")
    settle(p)
    p.mouse.click(*centre(p, "#stage [data-box=title]"))
    p.click("#fmt-text [data-a=align][data-v=right]")
    assert "\nstyle: {title_align: right}\n" in save(p, rig)
    align = "getComputedStyle(document.querySelector('#stage [data-box=title]')).textAlign"
    assert p.evaluate(align) == "right"
    p.click("#thumbs .th:nth-child(1)")
    p.wait_for_function("document.querySelector('#pos')?.textContent.startsWith('1/')")
    settle(p)
    assert p.evaluate(align) != "right"
