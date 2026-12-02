"""The deck's own `theme:` overrides of its template, and Design > Customize that writes them."""

import copy
import json

from helpers import THEME, VIEW, at, css, export_row, go, ready, tab, until
from test_appearance import hue_gap, token

CUSTOMIZE = "[data-command='slides.customize-theme']"
STAGE = "document.querySelector('#stage')"
ACCENT = f"getComputedStyle({STAGE}).getPropertyValue('--accent').trim()"
LOGO_URL = "/plugins/slides/api/theme_asset/abc123/logo.png"
# a 200 x 100 picture: taller than the 64 px corner box it is drawn in, so its height is the box's
LOGO_SVG = (
    '<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100">'
    '<rect width="200" height="100" fill="#c00"/></svg>'
)

# the fixture template, its first layout given colours of its own and the template a logo
LAYOUT_BG, LAYOUT_FG = "#ffffff", "#000000"
LOOK = copy.deepcopy(THEME)
LOOK["layouts"]["Title Slide"]["tokens"] = {"--bg": LAYOUT_BG, "--fg": LAYOUT_FG}
LOOK["assets"] = {"base": "/plugins/slides/api/theme_asset/abc123/", "logo": "logo.png"}


def deck(theme="", *slides, keys=""):
    """A deck on the fixture template with the `theme:` value `theme` and the slides' text.

    `keys` are further front matter lines of the first slide.
    """
    key = f"theme: {theme}\n" if theme else ""
    return f"---\ntemplate: house.pptx\n{key}{keys}---\n" + "\n---\n".join(slides or ["# One\n"])


def serve_logo(page):
    """Answer the template logo's request with the 200 x 100 picture."""
    page.route(f"**{LOGO_URL}*", lambda r: r.fulfill(body=LOGO_SVG, content_type="image/svg+xml"))


def slide_token(p, name):
    """The custom property `name` on the slide shown."""
    return p.evaluate(
        "n => getComputedStyle(document.querySelector('#stage .slide')).getPropertyValue(n).trim()",
        name,
    )


def logo_height(p):
    """The height the template's logo is drawn at."""
    p.wait_for_selector("img.theme-logo")
    return p.evaluate("document.querySelector('img.theme-logo').getBoundingClientRect().height")


def test_a_deck_accent_overrides_the_templates_on_the_stage(open_deck):
    p = open_deck(deck('{accent: "#123456"}'), theme=THEME, **VIEW)
    p.wait_for_function(f"{ACCENT} === '#123456'")  # the value written in the deck
    assert p.errors == []


def test_a_deck_code_background_sets_the_panel_colour_of_code_cells(open_deck):
    p = open_deck(deck('{code_bg: "#1e3a34"}'), theme=THEME, **VIEW)
    p.wait_for_selector(".slide")
    assert slide_token(p, "--code-bg") == "#1e3a34" and p.errors == []


def test_a_deck_brand_colour_becomes_the_apps_accent(open_deck):
    p = open_deck(deck('{brand: "#6A1B9A"}'), theme=THEME, **VIEW)
    p.wait_for_selector(".slide")
    assert hue_gap(token(p, "--chrome-accent"), "rgb(106, 27, 154)") < 30  # not the orange accent


def test_a_deck_background_and_text_win_over_a_layouts_but_a_slides_own_text_wins(open_deck):
    text = deck(
        '{background: "#336699", text: "#ffeeaa"}',
        "# One\n",
        "layout: Title Slide\ntext: light\n---\n# Two\n",
        keys="layout: Title Slide\n",
    )
    p = open_deck(text, theme=LOOK, **VIEW)
    at(p, "1/2")
    assert (slide_token(p, "--bg"), slide_token(p, "--fg")) == ("#336699", "#ffeeaa")
    go(p, "ArrowRight", "2/2")
    p.wait_for_function("document.querySelector('#stage .slide h1').textContent === 'Two'")
    assert slide_token(p, "--bg") == "#336699" and slide_token(p, "--fg") == "#f6f6f6"
    # the same slide without the key shows the layout's own colours
    q = open_deck(deck(keys="layout: Title Slide\n"), theme=LOOK, **VIEW)
    at(q, "1/1")
    assert (slide_token(q, "--bg"), slide_token(q, "--fg")) == (LAYOUT_BG, LAYOUT_FG)


def test_a_slides_own_background_wins_over_the_decks_theme_background(open_deck):
    text = deck(
        '{background: "#336699"}',
        "# One\n",
        "background: #405060\n---\n# Two\n",
        keys="layout: Title Slide\n",
    )
    p = open_deck(text, theme=LOOK, **VIEW)
    at(p, "1/2")
    assert css(p, "#stage .slide", "backgroundColor") == "rgb(51, 102, 153)"
    go(p, "ArrowRight", "2/2")
    p.wait_for_function("document.querySelector('#stage .slide h1').textContent === 'Two'")
    assert css(p, "#stage .slide", "backgroundColor") == "rgb(64, 80, 96)" and p.errors == []


def test_a_deck_logo_size_scales_the_templates_logo(open_deck):
    p = open_deck(deck(), theme=LOOK, before=serve_logo, **VIEW)
    whole = logo_height(p)
    q = open_deck(deck("{logo_size: 50}"), theme=LOOK, before=serve_logo, **VIEW)
    assert abs(logo_height(q) - whole / 2) < 1  # half the height measured without the key


def test_a_value_that_is_not_valid_is_ignored_and_named(open_deck):
    p = open_deck(deck('{accent: red, heading_font: "A;B"}'), theme=THEME, **VIEW)
    p.wait_for_function("document.querySelector('#toast')?.textContent.includes('accent: red')")
    assert "heading_font: A;B" in p.inner_text("#toast")
    assert p.evaluate(ACCENT) == "#E4572E"  # the template's own, no silent default


def test_without_a_template_the_key_has_no_effect_and_the_pane_says_so(open_deck):
    p = open_deck('---\ntheme: {accent: "#123456"}\n---\n# One\n', **VIEW)
    p.wait_for_selector(".slide")
    assert p.evaluate(ACCENT) != "#123456"
    tab(p, "design").click(CUSTOMIZE)
    p.wait_for_selector("#fmt-custom .cu-note:visible")
    assert "template" in p.inner_text("#fmt-custom .cu-note")


def test_customize_writes_the_key_one_undo_removes_it_and_reset_clears_it(open_deck, rig):
    p = open_deck(deck(), theme=THEME, **VIEW)
    p.wait_for_selector(".slide")
    builds = len(rig.theme_calls)
    tab(p, "design").click(CUSTOMIZE)
    p.wait_for_selector("#fmt-custom .cu-swatch")
    p.click("#fmt-custom .cu-swatch[data-member=accent]")
    swatch = p.locator("#fmt-std .sw").nth(1)
    colour = swatch.get_attribute("data-c")
    swatch.click()
    p.wait_for_function(f"{ACCENT} === '{colour}'")
    p.keyboard.press("ControlOrMeta+s")
    until(lambda: rig.saved)
    assert f'theme: {{accent: "{colour}"}}' in rig.saved[-1]["text"]
    p.keyboard.press("ControlOrMeta+z")  # one step takes it back
    p.wait_for_function(f"{ACCENT} === '#E4572E'")
    p.keyboard.press("ControlOrMeta+Shift+z")
    p.wait_for_function(f"{ACCENT} === '{colour}'")
    p.click("#fmt-custom [data-reset=accent]")  # the member alone goes back to the template
    p.wait_for_function(f"{ACCENT} === '#E4572E'")
    p.click("#fmt-custom .cu-swatch[data-member=accent]")
    p.locator("#fmt-std .sw").nth(1).click()
    p.wait_for_function(f"{ACCENT} === '{colour}'")
    p.click("text=Reset to template")
    p.wait_for_function(f"{ACCENT} === '#E4572E'")
    p.keyboard.press("ControlOrMeta+s")
    until(lambda: "theme:" not in rig.saved[-1]["text"])
    assert len(rig.theme_calls) == builds and p.errors == []  # the service built nothing again


def test_the_panes_fonts_and_logo_size_write_their_members(open_deck, rig):
    p = open_deck(deck(), theme=LOOK, before=serve_logo, **VIEW)
    p.wait_for_selector(".slide")
    tab(p, "design").click(CUSTOMIZE)
    p.select_option("#fmt-custom select[data-member=heading_font]", "Verdana")
    p.wait_for_function(
        f"getComputedStyle({STAGE}).getPropertyValue('--font-head').includes('Verdana')"
    )
    p.fill("#fmt-custom input[data-member=logo_size]", "50")
    p.keyboard.press("ControlOrMeta+s")
    until(lambda: rig.saved)
    assert 'theme: {heading_font: "Verdana", logo_size: 50}' in rig.saved[-1]["text"]


def test_the_pptx_post_carries_the_decks_background_text_and_heading_font(open_deck):
    custom = '{background: "#336699", text: "#FFEEAA", heading_font: "Verdana"}'
    p = ready(open_deck(deck(custom), theme=THEME, **VIEW))
    seen = []

    def grab(route):
        seen.append(json.loads(route.request.post_data))
        route.abort()  # the post is the subject; the fixture template is no real .pptx file

    p.route("**/plugins/slides/api/export*", grab)
    export_row(p, "pptx")
    until(lambda: seen)
    spec = seen[0]["spec"]
    assert spec["bg"].lower() == "#336699" and spec["fg"].lower() == "#ffeeaa"
    assert spec["fonts"]["head"] == "Verdana"
