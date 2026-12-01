"""Tests of the appearance: macro theme, mode, accent, material and the gear panel.

They read the resolved colours the browser computes, so a token that is wrong in one theme or
mode shows up as a contrast or a placement failure, whatever file it comes from.
"""

import colorsys
import re

import pytest
from helpers import THEME, connect, css, prefer, ratio, until, urls

DECK = "# Title\n\nbody text\n\n---\n\n# Two\n"
# the accents of macOS 26 in light mode, graphite included
MAC_ACCENTS = [
    "#007AFF",
    "#953DFF",
    "#F74F9E",
    "#FF5257",
    "#F7821B",
    "#FFC600",
    "#62BA46",
    "#8C8C8C",
]
PRES = "document.querySelector('.deck-root').classList.contains('presenting')"
THEMES = ["glass", "expressive"]
MODES = ["light", "dark"]
# the colour a probe element takes from `var(--token)`, as the browser resolves it
PROBE = """(n) => { const e = document.body.appendChild(document.createElement('i'));
  e.style.color = `var(${n})`; const c = getComputedStyle(e).color; e.remove(); return c; }"""


def channels(colour):
    """(r, g, b, alpha) of a computed CSS colour, channels on the 0-255 scale."""
    nums = [float(x) for x in re.findall(r"[\d.]+", colour)]
    scale = 255 if colour.startswith("color(srgb") else 1
    return (*[v * scale for v in nums[:3]], nums[3] if len(nums) > 3 else 1.0)


def over(top, ground):
    """The colour of the CSS colour `top` painted over the opaque `ground`."""
    (r, g, b, a), (gr, gg, gb, _) = channels(top), channels(ground)
    return f"rgb({r * a + gr * (1 - a)}, {g * a + gg * (1 - a)}, {b * a + gb * (1 - a)})"


def token(p, name):
    """The resolved colour of a custom property, for the mode in force."""
    return p.evaluate(PROBE, name)


def hue(colour):
    """The hue of a colour in degrees."""
    r, g, b, _ = channels(colour)
    return colorsys.rgb_to_hls(r / 255, g / 255, b / 255)[0] * 360


def hue_gap(a, b):
    """The angle between two hues, 0 to 180 degrees."""
    d = abs(hue(a) - hue(b)) % 360
    return min(d, 360 - d)


def platform(name):
    """A `before` hook that makes the browser report `name` as the platform of the device."""
    return lambda pg: pg.add_init_script(
        f"Object.defineProperty(Navigator.prototype, 'platform', {{get: () => '{name}'}});"
    )


def themed_page(open_deck, theme, mode, **kw):
    """A page showing DECK in `theme` and `mode` (the system scheme follows the mode)."""
    return open_deck(
        DECK,
        before=prefer(theme, mode),
        color_scheme=mode,
        viewport={"width": 1280, "height": 800},
        **kw,
    )


@pytest.mark.parametrize(
    ("name", "theme"),
    [
        ("MacIntel", "glass"),
        ("iPhone", "glass"),
        ("Linux x86_64", "expressive"),
        ("Win32", "expressive"),
    ],
)
def test_the_device_picks_the_default_theme(open_deck, name, theme):
    p = open_deck(DECK, before=platform(name))
    assert p.get_attribute("html", "data-theme") == theme
    assert p.input_value("#ap-theme") == "device"


def test_system_mode_follows_the_device_and_a_choice_overrides_it(open_deck):
    p = open_deck(DECK, color_scheme="dark")
    dark = token(p, "--chrome-canvas")
    p.emulate_media(color_scheme="light")
    light = token(p, "--chrome-canvas")
    assert p.get_attribute("html", "data-mode") == "system"
    assert ratio(dark, light) > 8
    p.click("#appearance-btn")
    p.select_option("#ap-mode", "dark")  # the device is light, the choice is dark
    assert token(p, "--chrome-canvas") == dark
    assert p.get_attribute("html", "data-mode") == "dark"


def test_the_accent_row_shows_the_accent_of_the_look_in_use(open_deck):
    p = open_deck(DECK, before=prefer("glass"))
    p.click("#appearance-btn")

    def shown():
        return [p.is_visible(f"#{i}") for i in ("ap-glass-accent", "ap-seed")]

    assert shown() == [True, False]
    p.select_option("#ap-theme", "expressive")
    assert shown() == [False, True]
    p.select_option("#ap-theme", "glass")
    assert shown() == [True, False]


def test_the_choices_survive_a_reload(open_deck):
    p = open_deck(DECK)
    p.click("#appearance-btn")
    p.select_option("#ap-theme", "expressive")
    p.select_option("#ap-mode", "dark")
    p.evaluate(  # a colour input takes its value from a script, then reports it as typed
        "(() => { const i = document.getElementById('ap-seed'); i.value = '#b3261e'; "
        "i.dispatchEvent(new Event('input', {bubbles: true})); })()"
    )
    accent = token(p, "--chrome-accent")
    p.reload()
    p.wait_for_selector(".slide")
    assert [p.get_attribute("html", a) for a in ("data-theme", "data-mode")] == [
        "expressive",
        "dark",
    ]
    assert (p.input_value("#ap-theme"), p.input_value("#ap-mode"), p.input_value("#ap-seed")) == (
        "expressive",
        "dark",
        "#b3261e",
    )
    assert token(p, "--chrome-accent") == accent


@pytest.mark.parametrize("theme", THEMES)
def test_the_templates_accent_becomes_the_chromes_accent(open_deck, theme):
    # a template without a dark brand colour (dk2): its first accent
    plain = open_deck(DECK, before=prefer(theme))
    before = token(plain, "--chrome-accent")
    p = open_deck(DECK, theme=THEME, before=prefer(theme))
    p.wait_for_selector(".slide")
    accent = token(p, "--chrome-accent")
    assert accent != before
    assert hue_gap(accent, "rgb(228, 87, 46)") < 30  # the template's orange, not the default blue


@pytest.mark.parametrize("theme", THEMES)
def test_a_templates_dark_brand_colour_becomes_the_chromes_accent(open_deck, theme):
    branded = {**THEME, "tokens": {**THEME["tokens"], "--dk2": "#6A1B9A"}}  # a purple dk2
    p = open_deck(DECK, theme=branded, before=prefer(theme))
    p.wait_for_selector(".slide")
    # the purple brand colour, not the orange first accent
    assert hue_gap(token(p, "--chrome-accent"), "rgb(106, 27, 154)") < 30


def test_a_coloured_first_dark_colour_is_the_brand_before_the_second(open_deck):
    # the corporate template's own pair: dk1 its navy, dk2 a grey-blue of nearly the same hue; Glass
    # wears the accent as it is, so the channels tell the two apart
    corp = {**THEME, "tokens": {**THEME["tokens"], "--dk1": "#12303F", "--dk2": "#335E6F"}}
    p = open_deck(DECK, theme=corp, before=prefer("glass"))
    p.wait_for_selector(".slide")
    assert channels(token(p, "--chrome-accent"))[:3] == (18, 48, 63)  # the navy dk1


def test_the_macs_accent_and_glass_setting_arrive_as_an_event(open_deck):
    p = open_deck(DECK, before=prefer("glass"))
    assert p.get_attribute("html", "data-material") == "tinted"
    p.host_event(
        {"ev": "appearance", "glass": "clear", "reduce_transparency": False, "accent": "#953DFF"}
    )
    p.wait_for_function("document.documentElement.dataset.material === 'clear'")
    assert channels(token(p, "--chrome-accent"))[:3] == (149, 61, 255)
    p.click("#appearance-btn")
    p.select_option("#ap-glass-accent", "colour")  # an own colour replaces the Mac's
    assert channels(token(p, "--chrome-accent"))[:3] != (149, 61, 255)


@pytest.mark.parametrize("mode", MODES)
def test_every_accent_the_mac_offers_keeps_its_text_readable(open_deck, mode):
    p = themed_page(open_deck, "glass", mode)
    pane = "rgb(250, 251, 253)" if mode == "light" else "rgb(35, 38, 45)"
    inline = "document.documentElement.style.getPropertyValue('--chrome-accent')"
    shown = ""
    for accent in MAC_ACCENTS:
        p.host_event(
            {"ev": "appearance", "glass": None, "reduce_transparency": None, "accent": accent}
        )
        p.wait_for_function(f"(shown) => {inline} !== shown", arg=shown)
        shown = p.evaluate(inline)
        assert ratio(token(p, "--chrome-on-accent"), token(p, "--chrome-accent")) >= 4.5, accent
        assert ratio(token(p, "--chrome-accent-text"), pane) >= 4.5, accent


def test_reduced_transparency_makes_the_surfaces_opaque(open_deck):
    p = open_deck(DECK, before=prefer("glass"))
    assert css(p, "#top", "backdropFilter") != "none"
    assert channels(css(p, "#top", "backgroundColor"))[3] < 1
    p.host_event({"ev": "appearance", "glass": None, "reduce_transparency": True, "accent": None})
    p.wait_for_function("document.documentElement.dataset.material === 'opaque'")
    assert css(p, "#top", "backdropFilter") == "none"
    assert channels(css(p, "#top", "backgroundColor"))[3] == 1


@pytest.mark.parametrize("theme", THEMES)
@pytest.mark.parametrize("mode", MODES)
def test_every_text_role_reaches_wcag_aa(open_deck, theme, mode):
    p = themed_page(open_deck, theme, mode)
    t = lambda n: token(p, n)  # noqa: E731 - a short name for the table below
    canvas, accent = t("--chrome-canvas"), t("--chrome-accent")
    # the worst ground a Glass pane has under it: the accent's glow over the canvas
    r, g, b, _ = channels(accent)
    ground = over(f"rgba({r}, {g}, {b}, 0.6)", canvas)
    pane = over(t("--chrome-bg"), ground)
    surface = over(t("--chrome-surface"), ground)
    pairs = {
        "text on pane": (t("--chrome-text"), pane),
        "muted on pane": (t("--chrome-muted"), pane),
        "accent text on pane": (t("--chrome-accent-text"), pane),
        "text on canvas": (t("--chrome-text"), canvas),
        "muted on canvas": (t("--chrome-muted"), canvas),
        "text on menu": (t("--chrome-text"), surface),
        "muted on menu": (t("--chrome-muted"), surface),
        "button": (t("--chrome-button-text"), over(t("--chrome-button"), pane)),
        "on accent": (t("--chrome-on-accent"), accent),
        "selected": (t("--chrome-on-selected"), t("--chrome-selected")),
        "tab": (t("--chrome-tab-on-text"), over(t("--chrome-tab-on"), pane)),
        "slide text": (t("--text"), t("--bg")),
        "slide secondary": (t("--text-2"), t("--bg")),
        "slide muted": (t("--muted"), t("--bg")),
        "slide accent": (t("--accent"), t("--bg")),
        "slide headline": (css(p, ".slide h1", "color"), t("--bg")),
        "slide status": (t("--accent-2"), t("--surface")),
        **{
            f"slide code {k}": (t(f"--hl-{k}"), t("--surface"))
            for k in ("keyword", "string", "number", "comment", "func", "type")
        },
    }
    low = {k: round(ratio(a, b), 2) for k, (a, b) in pairs.items() if ratio(a, b) < 4.5}
    assert not low, low


@pytest.mark.parametrize("theme", THEMES)
@pytest.mark.parametrize("mode", MODES)
def test_the_slides_without_a_template_follow_the_editors_mode(open_deck, theme, mode):
    p = themed_page(open_deck, theme, mode)
    p.wait_for_selector(".slide")
    background = channels(css(p, "#stage", "backgroundColor"))
    assert (sum(background[:3]) / 3 > 128) == (mode == "light")


@pytest.mark.parametrize("theme", THEMES)
def test_presenting_paints_no_glass(open_deck, theme):
    p = open_deck(DECK, before=prefer(theme))
    p.keyboard.press("f")
    p.wait_for_function(PRES)
    glass = p.evaluate(
        """() => [...document.querySelectorAll('body, body *')]
          .filter((e) => e.getClientRects().length && getComputedStyle(e).backdropFilter !== 'none')
          .map((e) => e.id || e.className || e.tagName)"""
    )
    assert glass == []
    assert css(p, "body", "paddingTop") == "0px"


def mac_settings(glass="clear", reduce_transparency=False, accent="#953dff"):
    """The `appearance` event a host sends for the Mac's settings (Clear glass, purple accent)."""
    return {
        "ev": "appearance",
        "glass": glass,
        "reduce_transparency": reduce_transparency,
        "accent": accent,
    }


def test_the_macs_settings_travel_from_the_host_to_the_page(page, rig):
    rig.broadcast(mac_settings())
    page.wait_for_function("document.documentElement.dataset.material === 'clear'")
    assert channels(token(page, "--chrome-accent"))[:3] == (149, 61, 255)
    rig.broadcast(mac_settings(reduce_transparency=True))  # Reduce transparency is turned on
    page.wait_for_function("document.documentElement.dataset.material === 'opaque'")
    assert css(page, "#top", "backdropFilter") == "none"


def test_a_change_of_mode_sends_the_plot_colours_again(open_deck):
    p = open_deck(DECK, before=prefer("glass", "light"), color_scheme="light")
    connect(p)
    until(lambda: p.sent("setup"))
    light = p.sent("setup")[-1]["code"]
    p.click("#appearance-btn")
    p.select_option("#ap-mode", "dark")
    until(lambda: len(p.sent("setup")) == 2)
    assert p.sent("setup")[-1]["code"] != light
    assert p.get_attribute("html", "data-mode") == "dark"


@pytest.mark.parametrize(("name", "theme"), [("iPhone", "glass"), ("Linux armv8l", "expressive")])
def test_the_phone_remote_wears_the_phones_own_theme_and_mode(start, name, theme):
    p = start("remote")
    ph = start.phone(urls(p)["r"], 390, 844, scheme="dark", platform=name)
    ph.wait_for_function("document.getElementById('pos')?.textContent.startsWith('1 / 2')")
    assert ph.get_attribute("html", "data-theme") == theme
    assert sum(channels(css(ph, "body", "backgroundColor"))[:3]) < 200  # dark, as the phone is
    assert ratio(css(ph, "#notes", "color"), css(ph, "#notes", "backgroundColor")) >= 4.5
    assert not ph.errors


def test_the_audience_page_draws_the_presenters_look(start):
    p = start("both", before=prefer("expressive", "dark"), color_scheme="dark")
    phone = start.phone(urls(p)["v"], 390, 844, scheme="light", platform="iPhone")
    phone.wait_for_selector("#stage .slide h1")
    assert phone.get_attribute("html", "data-theme") == "expressive"  # not the iPhone's Glass
    assert phone.get_attribute("html", "data-mode") == "dark"  # not the phone's light
    assert sum(channels(css(phone, "#stage", "backgroundColor"))[:3]) < 300
    assert not phone.errors


def code_font(p):
    """The font family the live cell's editor on the stage wears."""
    return p.evaluate(
        "getComputedStyle(document.querySelector('.slide .cell .cm-scroller')).fontFamily"
    )


FONTS = {"mac": ["Menlo", "Monaco"], "powerpoint": ["Abadi"]}  # what the app's fonts route answers


def app_window(pg):
    """Play the app window: its flag, and the font list its fonts route answers."""
    pg.add_init_script("window.skydeAppWindow = true;")
    pg.route("**/api/app/fonts*", lambda r: r.fulfill(json=FONTS))
    for chrome_route in ("menu", "icon", "log"):
        pg.route(f"**/api/app/{chrome_route}*", lambda r: r.fulfill(status=204))


def first_family(p):
    """The first family of the live cell's font stack, without quotes."""
    return code_font(p).split(",")[0].strip().strip("\"'")


def test_the_code_font_is_menlo_until_chosen_and_survives_a_reload(open_deck):
    p = open_deck("# T\n```{code-cell} python\n:id: a\nx = 1\n```\n", before=app_window)
    p.wait_for_selector(".slide .cell .cm-scroller")
    assert first_family(p) == "Menlo"
    p.click("#appearance-btn")
    p.wait_for_selector("#ap-code-font option[value=Monaco]", state="attached")
    p.select_option("#ap-code-font", "Monaco")
    assert first_family(p) == "Monaco"
    p.reload()
    p.wait_for_selector(".slide .cell .cm-scroller")
    assert first_family(p) == "Monaco"
    p.click("#appearance-btn")
    p.select_option("#ap-code-font", "theme")
    assert not p.evaluate("document.documentElement.style.getPropertyValue('--font-code-user')")
    assert first_family(p) not in ("Menlo", "Monaco")


def test_written_code_and_inline_code_wear_the_chosen_code_font_too(open_deck):
    p = open_deck("# T\n```python\nx = 1\n```\n\nSay `y`.\n", before=app_window)
    p.wait_for_selector(".slide pre")
    p.click("#appearance-btn")
    p.wait_for_selector("#ap-code-font option[value=Monaco]", state="attached")
    p.select_option("#ap-code-font", "Monaco")
    families = p.evaluate(
        "[...document.querySelectorAll('.slide pre, .slide code')]"
        ".map(e => getComputedStyle(e).fontFamily.split(',')[0].replace(/[\"']/g, ''))"
    )
    assert families and set(families) == {"Monaco"}  # the family chosen in the select


def test_the_code_font_list_holds_the_macs_families_and_powerpoints_own(open_deck):
    p = open_deck("# T\n", before=app_window)
    p.click("#appearance-btn")
    p.wait_for_selector("#ap-code-font option[value=Abadi]", state="attached")
    groups = p.evaluate(
        "[...document.querySelectorAll('#ap-code-font optgroup')]"
        ".map((g) => [g.label, [...g.children].map((o) => o.value)])"
    )
    assert groups == [
        ["On this Mac", FONTS["mac"]],
        ["PowerPoint's own (shown here in a fallback)", FONTS["powerpoint"]],
    ]
    assert p.input_value("#ap-code-font") == "Menlo"


def test_a_browser_tab_offers_the_default_code_font_and_asks_for_no_list(open_deck):
    asked = []
    p = open_deck("# T\n", before=lambda pg: pg.on("request", lambda r: asked.append(r.url)))
    p.click("#appearance-btn")
    values = p.evaluate(
        "[...document.querySelectorAll('#ap-code-font option')].map((o) => o.value)"
    )
    assert values == ["theme", "Menlo"]
    assert not [url for url in asked if "/api/app/fonts" in url]
