"""Tests of the deck theme: tokens.

They cover background, boxes, canvas colour, trust prompt and presenting letterbox.
"""

import copy
import io

from helpers import THEME, VIEW, WEB, at, prefer, ratio, settle, sheet, tab, until
from PIL import Image

TRUST_DECK = "---\ntemplate: docs\n---\n# One\n"


UNT = {
    "template": "docs",
    "python": "/usr/bin/python3",
    ("command"): (
        "/usr/bin/python3 -m sphinx -b html (runs the conf.py of docs), then headless Chrome"
    ),
}


def test_not_now_keeps_the_default_theme_and_does_not_ask_again(open_deck, rig):
    rig.themes = {"docs": WEB}
    p = open_deck(TRUST_DECK, untrusted=UNT)
    p.wait_for_selector("dialog.ptrust[open]")
    txt = p.inner_text("dialog.ptrust")
    assert (
        "builds its theme by running code on this Mac" in txt
        and UNT["command"] in txt
        and "Trust this deck?" in txt
    )
    p.click("dialog.ptrust [data-trust=no]")
    p.wait_for_selector("dialog.ptrust", state="detached")
    assert "untrusted template" in p.inner_text("#toast") and rig.trusted == []
    assert (
        p.evaluate(
            (
                "getComputedStyle(document.querySelector('#stage')).getPropertyValue('--header-bg')"
                ".trim()"
            )
        )
        != "#123456"
    )
    assert rig.declined  # "Not now" is remembered by the host for the run
    p.reload()
    p.wait_for_selector("#stage .slide")
    p.wait_for_function(
        "document.querySelector('#toast').textContent.includes('untrusted template')"
    )  # the notice is shown, after which a question would be asked
    assert not p.query_selector("dialog.ptrust") and "untrusted template" in p.inner_text(
        "#toast"
    )  # no new question; the notice stays


def test_trust_loads_the_theme(open_deck, rig):
    rig.themes = {"docs": WEB}
    p = open_deck(TRUST_DECK, untrusted=UNT)
    p.wait_for_selector("dialog.ptrust[open]")
    p.click("dialog.ptrust [data-trust=yes]")
    p.wait_for_function(
        (
            "getComputedStyle(document.querySelector('#stage')).getPropertyValue('--header-bg').tri"
            "m() === '#123456'"
        )
    )
    assert rig.trusted and rig.trusted[0]["template"] == "docs" and p.errors == []


def test_a_rebuild_that_first_asks_to_trust_still_rebuilds_after_allow(open_deck, rig):
    rig.themes = {"docs": WEB}
    p = open_deck(TRUST_DECK, untrusted=UNT)
    p.wait_for_selector("dialog.ptrust[open]")
    p.click("dialog.ptrust [data-trust=yes]")
    p.wait_for_selector(".master img.logo, .m-logo img")
    # the host forgot the grant and the site's logo changed: Rebuild template asks, then rebuilds
    rig.trusted = []
    rig.themes = {"docs": {**WEB, "assets": {**WEB["assets"], "logo": "logo2.png"}}}
    tab(p, "design").click("[data-command='slides.rebuild-template']")
    p.wait_for_selector("dialog.ptrust[open]")
    p.click("dialog.ptrust [data-trust=yes]")
    p.wait_for_function(
        "document.querySelector('.master img.logo, .m-logo img')?.src.includes('logo2.png')"
    )
    assert [call.get("rebuild") for call in rig.theme_calls][-2:] == [True, True]


THEME_DECK = """---
template: fixture.pptx
layout: title
footer: Fixture Co
logo: logo.png
page_numbers: true
---
# Big title
Subtitle text

---
layout: default
---
# Content title
Body paragraph
::: block {#lg x=60 y=12 w=35 h=20}
Block **text**
:::
```{code-cell} python
:id: t
:x: 10
:y: 50
:w: 40
:h: 30
:show: code
ticker
```
```{output} t
:x: 55
:y: 50
:w: 40
:h: 30
```
```{gauges}
:x: 60
:y: 35
:w: 30
```

---
layout: default
footer: false
---
# Third
::: block {#lg x=5 y=60 w=50 h=20}
ignored duplicate definition
:::
```{output} t
:x: 10
:y: 20
:w: 50
:h: 30
```

---
layout: two-cols
---
# Cols
::left::
left text
::right::
right text
"""


def rect(p, sel):
    return p.evaluate(
        (
            "s => { const r = document.querySelector(s).getBoundingClientRect(); return [r.x, r.y, "
            "r.width, r.height]; }"
        ),
        sel,
    )


def check(p, sel, x, y, w, h):
    sx, sy, sw, sh = rect(p, "#stage")
    got = rect(p, sel)
    want = [sx + sw * x / 100, sy + sh * y / 100, sw * w / 100, sh * h / 100]
    assert all(abs(a - b) <= 1 for a, b in zip(got, want)), (sel, got, want)


def themed(open_deck, **kw):
    return open_deck(THEME_DECK, theme=THEME, viewport={"width": 1600, "height": 900}, **kw)


def test_theme_tokens_background_and_boxes(open_deck):
    p = themed(open_deck)

    def root(n):
        return p.evaluate(
            f"getComputedStyle(document.querySelector('#stage')).getPropertyValue('{n}').trim()"
        )

    assert (
        root("--accent") == "#E4572E"
        and root("--font-head") == '"Georgia", sans-serif'
        and "Verdana" in root("--font")
    )
    assert p.locator(".slide > .bg svg ellipse").count() == 1  # title layout background
    check(p, ".box[data-role=title]", 10, 30, 80, 20)
    assert (
        p.inner_text(".box[data-role=title] h1") == "Big title"
        and p.inner_text(".box[data-role=subtitle]") == "Subtitle text"
    )
    p.keyboard.press("ArrowRight")
    at(p, "2/4")
    settle(p)
    assert p.locator(".slide > .bg svg polygon").count() == 1
    assert p.inner_text(
        ".box[data-role=title] h1"
    ) == "Content title" and "Body paragraph" in p.inner_text(".box[data-role=body]")
    check(p, ".box[data-role=body]", 5, 20, 90, 65)
    p.keyboard.press("End")
    at(p, "4/4")
    settle(p)
    assert "left text" in p.inner_text(".box[data-role=body]") and "right text" in p.inner_text(
        ".box[data-role=body2]"
    )
    check(p, ".box[data-role=body2]", 52, 20, 43, 65)
    # the family list, parsed: Chrome serialises a quoted name, WebKit may drop the quotes
    families = p.evaluate(
        "getComputedStyle(document.querySelector('.box[data-role=body2]'))"
        ".fontFamily.split(',').map(f => f.trim().replace(/^[\"']|[\"']$/g, ''))"
    )
    assert families == ["Nixie One", "sans-serif"]  # literal family
    assert p.errors == []


def test_a_template_is_built_in_the_apps_mode_and_again_when_the_mode_changes(open_deck, rig):
    rig.themes = {"docs": WEB}
    p = open_deck("---\ntemplate: docs\n---\n# One\n", color_scheme="dark")
    until(lambda: [c["mode"] for c in rig.theme_calls] == ["dark"])
    p.emulate_media(color_scheme="light")  # the app's mode follows the system's
    until(lambda: [c["mode"] for c in rig.theme_calls] == ["dark", "light"])
    # a deck that names its mode keeps it, whatever the app's
    q = open_deck("---\ntemplate: docs\ntemplate_mode: light\n---\n# One\n", color_scheme="dark")
    until(lambda: rig.theme_calls[-1]["mode"] == "light")
    assert p.errors == [] and q.errors == []


def test_a_slow_template_build_says_it_is_applying_the_template(open_deck, rig):
    rig.themes, rig.theme_seconds = {"docs": WEB}, 2
    p = open_deck("# One\n", **VIEW)
    tab(p, "design").click("[data-command='slides.template']")
    p.locator("#menu button:visible").filter(has_text="Path or web address").first.click()
    p.fill("#ask-in", "docs")
    p.keyboard.press("Enter")
    p.wait_for_selector("#loading:not([hidden])")
    assert p.inner_text("#loading") == "Applying the template…"
    p.wait_for_selector("#loading", state="hidden", timeout=10000)  # gone once it is applied
    assert p.errors == []


def test_a_template_title_slides_headline_takes_its_boxs_colour_and_size(open_deck):
    p = themed(open_deck)
    headline = p.evaluate(
        "(() => { const s = getComputedStyle(document.querySelector('.box[data-role=title] h1'));"
        " return [s.color, s.fontSize]; })()"
    )
    # the fixture's title box: white (#FFFFFF) at 96 px; the accent (#E4572E) is not taken
    assert headline == ["rgb(255, 255, 255)", "96px"]


def test_theme_stage_height_and_no_theme(open_deck):
    t = copy.deepcopy(THEME)
    t["stage"]["h"] = 1440
    p = open_deck(THEME_DECK, theme=t)
    assert p.evaluate(
        (
            "[document.querySelector('#stage').offsetWidth, "
            "document.querySelector('#stage').offsetHeight]"
        )
    ) == [1920, 1440]
    q = open_deck(THEME_DECK)
    assert q.evaluate(
        (
            "[document.querySelector('#stage').offsetWidth, "
            "document.querySelector('#stage').offsetHeight]"
        )
    ) == [1920, 1080]
    assert q.locator(".bg").count() == 0 and q.locator(".box[data-role=title]").count() == 0


def test_theme_positioned_nodes_and_show(open_deck):
    p = themed(open_deck)
    p.keyboard.press("ArrowRight")
    at(p, "2/4")
    settle(p)
    check(p, ".slot[data-block=lg]", 60, 12, 35, 20)
    check(p, ".slot[data-for=t]", 10, 50, 40, 30)
    check(p, ".slot[data-output=t]", 55, 50, 40, 30)
    check(
        p,
        ".slot[data-gauges]",
        60,
        35,
        30,
        0 + (rect(p, ".slot[data-gauges]")[3] / rect(p, "#stage")[3] * 100),
    )
    assert "Block" in p.inner_text(".slot[data-block=lg]")
    # :show: code -> the cell shows its editor only; its output node sits in the {output} block
    assert (
        p.is_visible(".cell[data-cell=t] .editor")
        and p.locator(".cell[data-cell=t] .out").count() == 0
    )
    assert p.locator(".slot[data-output=t] > .out").count() == 1


def test_theme_output_block_streams_on_another_slide(open_deck):
    p = themed(open_deck)
    sheet(p)
    p.click("#connect")
    p.wait_for_selector("#status:has-text('idle')")
    p.keyboard.press("ArrowRight")
    at(p, "2/4")
    settle(p)
    p.evaluate("document.querySelector('.slot[data-output=t] > .out').__mark = 1")
    p.click(".cell .run")
    p.wait_for_function(
        "document.querySelector('.slot[data-output=t]')?.innerText.includes('tick2')"
    )
    p.keyboard.press("ArrowRight")
    at(p, "3/4")
    settle(p)  # slide 3: output-only block, no cell on it
    assert p.locator(".cell").count() == 0
    n0 = p.inner_text(".slot[data-output=t]").count("tick")
    p.wait_for_function(
        (
            "(n) => document.querySelector('.slot[data-output=t]').innerText.split('tick').length "
            "- 1 > n"
        ),
        arg=n0,
    )
    assert p.evaluate("document.querySelector('.slot[data-output=t] > .out').__mark") == 1
    check(p, ".slot[data-output=t]", 10, 20, 50, 30)
    p.keyboard.press("ArrowLeft")
    settle(p)
    tab(p, "code")
    p.click("#interrupt")


def test_master_footer_and_slide_number_come_from_the_theme(open_deck, rig):
    p = themed(open_deck)  # slide 1 (title layout has no footer boxes: default corners)
    assert (
        p.inner_text(".m-footer") == "Fixture Co"
        and p.inner_text(".m-number") == "1"
        and p.locator(".m-logo img").count() == 1
    )
    assert p.get_attribute(".m-logo img", "src") == f"/files/logo.png?token={rig.token}"
    p.keyboard.press("ArrowRight")
    at(p, "2/4")
    settle(p)  # layout with footer/date/slide_number boxes
    assert (
        p.inner_text(".box[data-role=footer]") == "Fixture Co"
        and p.inner_text(".box[data-role=slide_number]") == "2"
    )
    check(p, ".box[data-role=footer]", 30, 93, 40, 5)
    assert p.locator(".box[data-role=date] img.logo").count() == 1
    p.keyboard.press("ArrowRight")
    at(p, "3/4")
    settle(p)  # footer: false
    assert (
        p.locator(".slide .master", has_text="Fixture Co").count() == 0
        and p.inner_text(".box[data-role=slide_number]") == "3"
    )


def test_theme_block_id_morph_with_position_change(open_deck):
    p = themed(open_deck)
    p.keyboard.press("ArrowRight")
    at(p, "2/4")
    settle(p)
    p.evaluate("document.querySelector('.block').__mark = 'm'")
    a = rect(p, ".block")
    assert (
        p.evaluate("getComputedStyle(document.querySelector('.block')).viewTransitionName")
        == "b-lg"
    )
    p.keyboard.press("ArrowRight")
    at(p, "3/4")
    settle(p)
    assert p.evaluate("document.querySelector('.block').__mark") == "m" and "Block" in p.inner_text(
        ".block"
    )  # first definition wins
    check(p, ".slot[data-block=lg]", 5, 60, 50, 20)
    assert rect(p, ".block") != a


def test_theme_error_toast_and_demo_without_template(open_deck):
    p = open_deck(THEME_DECK, theme=None, theme_error="bad pptx")
    p.wait_for_function("document.querySelector('#toast')?.textContent.includes('bad pptx')")
    assert p.locator(".slide").count() == 1 and p.errors == []


def test_a_template_that_fails_stays_named_and_try_again_applies_it_once_it_builds(open_deck, rig):
    p = open_deck(THEME_DECK, theme=None, theme_error="the site did not answer in time")
    p.wait_for_selector("#toast.err:has-text('the site did not answer in time')")
    p.wait_for_timeout(4000)  # longer than a passing message lasts
    assert p.is_visible("#toast.err")
    rig.extra = {"theme": THEME}  # the site answers now
    p.click("#toast button:has-text('Try again')")
    # the fixture template's first accent, written in its theme JSON
    p.wait_for_function(
        "getComputedStyle(document.querySelector('#stage')).getPropertyValue('--accent').trim()"
        f" === '{THEME['tokens']['--accent1']}'"
    )


def test_theme_contrast_with_swapped_slots_and_chrome_untouched(open_deck):
    # like the real template: dk1 is white, lt1 is the background; the text colour comes from --fg
    p = themed(open_deck)
    sheet(p)
    p.click("#connect")
    p.wait_for_selector("#status:has-text('idle')")
    p.keyboard.press("ArrowRight")
    at(p, "2/4")
    settle(p)
    p.click(".cell .run")
    p.wait_for_selector(".slot[data-output=t] pre")
    p.evaluate("document.activeElement.blur()")
    p.host_event(
        {
            "ev": "metrics",
            "t": 0,
            "cpu": {"pct": 42, "n": 8},
            "ram": {"used": 1, "total": 2},
            "gpus": [],
        }
    )
    p.wait_for_selector(".slot .gauge:not(.na)")

    def col(sel, prop="color"):
        return p.evaluate("([s, q]) => getComputedStyle(document.querySelector(s))[q]", [sel, prop])

    def bg(sel):  # first non-transparent background up the tree
        return p.evaluate(
            (
                "s => { for (let e = document.querySelector(s); e; e = e.parentElement) { const c "
                "= getComputedStyle(e).backgroundColor; if (!c.endsWith(', 0)') && c !== "
                "'transparent') return c; } }"
            ),
            sel,
        )

    for sel in [
        ".box[data-role=title] h1",
        ".box[data-role=body]",
        ".cell .cm-line",
        ".slot .gauge text",
        ".slot[data-output=t] pre",
    ]:
        assert ratio(col(sel), bg(sel)) >= 4.5, (sel, col(sel), bg(sel))
    # chrome keeps the app tokens: the template's colours reach the stage, not the page
    chrome_text = p.evaluate(
        "(() => { const e = document.body.appendChild(document.createElement('i')); "
        "e.style.color = 'var(--chrome-text)'; const c = getComputedStyle(e).color; "
        "e.remove(); return c; })()"
    )
    token = "(id) => getComputedStyle(document.querySelector(id)).getPropertyValue('--bg').trim()"
    assert col("[data-command='slides.run-all']") == chrome_text
    assert p.evaluate(token, "html") != p.evaluate(token, "#stage")
    assert (
        ratio(col("[data-command='slides.run-all']"), bg("[data-command='slides.run-all']")) >= 4.5
    )


PAGE_DECK = """---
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


def open_page(open_deck, deck=PAGE_DECK, **kw):
    p = open_deck(deck, **VIEW, **kw)
    p.wait_for_selector(".slide")
    return p


def test_the_app_background_shows_around_the_slide_and_presenting_letterboxes_in_its_colour(
    open_deck,
):
    def bg(p):
        return p.evaluate("getComputedStyle(document.querySelector('#viewport')).backgroundColor")

    light = open_page(
        open_deck,
        "# A\n",
        theme={**WEB, "tokens": {**WEB["tokens"], "--bg": "#ffffff", "--fg": "#222222"}},
    )
    dark = open_page(
        open_deck,
        "# A\n",
        theme={**WEB, "tokens": {**WEB["tokens"], "--bg": "#101820", "--fg": "#ffffff"}},
    )
    assert bg(light) == bg(dark) == "rgba(0, 0, 0, 0)"  # clear: the page behind the panes shows
    light.evaluate("window.__skydeTest.present()")
    light.wait_for_function("document.querySelector('.deck-root').classList.contains('presenting')")
    assert bg(light) == "rgb(255, 255, 255)"


def test_in_expressive_the_slide_sits_on_the_panes_colour(open_deck):
    p = open_page(open_deck, "# A\n", before=prefer("expressive"))
    colour = "getComputedStyle(document.querySelector('%s')).backgroundColor"
    assert p.evaluate(colour % "#viewport") == p.evaluate(colour % "#top")


# A picture cropped to its middle half (the crop the template's own XML names with a:srcRect):
# a red band over the middle half of a 100 x 100 picture, drawn in a viewport that shows only
# that half, so the whole viewport is red; the unit-square picture is nested as the exporter's
# theme builder writes it.
CROPPED_PICTURE = (
    "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 1920 1080'>"
    "<g><svg x='100' y='100' width='400' height='200' viewBox='0 0.25 1 0.5' "
    "preserveAspectRatio='none'><image width='1' height='1' preserveAspectRatio='none' "
    "href=\"data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 100 100'"
    "%3E%3Crect y='25' width='100' height='50' fill='%23ff0000'/%3E%3C/svg%3E\"/></svg></g></svg>"
)

NUMBERED_LAYOUT = {
    "type": "obj",
    "background": CROPPED_PICTURE,
    "boxes": {
        "body": {
            "x": 5,
            "y": 20,
            "w": 90,
            "h": 60,
            "font": "body",
            "size": 40,
            "color": "#FFFFFF",
            "align": "l",
            "valign": "t",
            "bold": False,
        },
        "slide_number": {
            "x": 96.33,
            "y": 94.02,
            "w": 2.87,
            "h": 4.04,
            "font": "Arial",
            "size": 12,
            "color": "#E8E8E3",
            "align": "r",
            "valign": "t",
            "bold": False,
        },
    },
}


def numbered_theme():
    """The fixture theme with a layout that has a body, a slide number and no title box."""
    t = copy.deepcopy(THEME)
    t["layouts"]["Numbered"] = NUMBERED_LAYOUT
    t["aliases"]["default"] = "Numbered"
    return t


NUMBERED_DECK = "---\npage_numbers: true\n---\n# Only a heading\n\n---\n# Heading\nBody text\n"


def test_a_heading_only_slide_of_a_layout_without_a_title_box_shows_its_heading(open_deck):
    p = open_deck(NUMBERED_DECK, theme=numbered_theme(), **VIEW)
    assert p.inner_text(".box[data-role=body] h1") == "Only a heading"
    p.keyboard.press("ArrowRight")
    at(p, "2/2")
    settle(p)
    assert p.inner_text(".box[data-role=body] h1") == "Heading"
    assert "Body text" in p.inner_text(".box[data-role=body]")
    assert p.errors == []


def test_the_page_number_is_drawn_inside_its_box_in_the_boxs_colour(open_deck):
    p = open_deck(NUMBERED_DECK, theme=numbered_theme(), **VIEW)
    number = p.locator(".box[data-role=slide_number]")
    assert number.inner_text() == "1"
    assert number.evaluate("e => getComputedStyle(e).color") == "rgb(232, 232, 227)"
    check(p, ".box[data-role=slide_number]", 96.33, 94.02, 2.87, 4.04)
    assert p.locator(".m-number").count() == 0  # the generic corner number is not drawn


def test_a_cropped_picture_shows_only_its_window_stretched_to_its_frame(open_deck):
    p = open_deck(NUMBERED_DECK, theme=numbered_theme(), **VIEW)
    stage = p.locator("#stage").bounding_box()
    scale = stage["width"] / 1920
    shot = p.screenshot(
        clip={"x": stage["x"], "y": stage["y"], "width": 600 * scale, "height": 400 * scale}
    )
    image = Image.open(io.BytesIO(shot)).convert("RGB")
    # the frame is (100, 100) to (500, 300) on the 1920 stage: its corners and middle are red
    for fx, fy in [(105, 105), (495, 105), (105, 295), (495, 295), (300, 200)]:
        assert image.getpixel((int(fx * scale), int(fy * scale))) == (255, 0, 0), (fx, fy)
    assert image.getpixel((int(300 * scale), int(95 * scale))) != (255, 0, 0)  # above the frame
