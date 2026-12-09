"""Every export draws a slide as the stage shows it.

The independent reference is the stage itself: the deck presented in a 1920 x 1080 window, where
the stage is drawn 1:1, photographed by the same browser. Each export's page is drawn at the same
size and compared with it: the app's stills document (the request the app window would get), the
browser's print sheet and the slide pictures. The deck holds what the exports lost before: a
background image, a gradient title, a diagram and an image; each route is drawn in the built-in
theme and in a native docs theme, whose zoomed slides the pages once drew 4/3 too large.
"""

import base64
import io
import json
import pathlib
import zipfile

import pytest
from helpers import export_row
from PIL import Image, ImageChops, ImageStat
from test_native import CSS as NATIVE_CSS
from test_native import THEME as NATIVE_THEME

SIZE = {"width": 1920, "height": 1080}

DECK = """---
background: back.svg
---
# <span style="color:linear-gradient(90deg, #E4528A, #42C4BE)">A gradient title</span>

::: block {#flow x=8 y=35 w=40 h=45}
```mermaid
flowchart LR
  start --> finish
```
:::

::: block {#logo x=60 y=35 w=25 h=25}
![the logo](logo.svg)
:::
"""

BACK = (
    '<svg xmlns="http://www.w3.org/2000/svg" width="160" height="90">'
    '<rect width="160" height="90" fill="#1d3557"/><circle cx="120" cy="60" r="30" fill="#e9c46a"/>'
    "</svg>"
)
LOGO = (
    '<svg xmlns="http://www.w3.org/2000/svg" width="40" height="40">'
    '<rect width="40" height="40" rx="8" fill="#2a9d8f"/></svg>'
)

# The largest mean difference per channel (0-255) an export may show against the stage. Same
# browser, same fonts, same size: what remains is edge anti-aliasing (measured below 1 on these
# slides); a lost background, title or diagram moves the mean by tens.
MOST_MEAN_DIFFERENCE = 2.0


# the themes every route is drawn in: the built-in one, and a native docs theme
THEMES = pytest.mark.parametrize("native", [False, True], ids=["built-in", "native-docs"])


def open_presentable(open_deck, rig, native, before=None):
    """The deck beside its two pictures, opened in a 1920 x 1080 window.

    `native` opens it in a native docs theme (test_native.py's); `before` gets the page before
    it loads.
    """
    folder = pathlib.Path(rig.dir.name)
    folder.mkdir(exist_ok=True)
    (folder / "back.svg").write_text(BACK)
    (folder / "logo.svg").write_text(LOGO)

    def prepare(page):
        if native:
            page.route(
                "**/plugins/slides/api/theme_asset/abc123/native.css*",
                lambda r: r.fulfill(body=NATIVE_CSS, content_type="text/css"),
            )
        if before:
            before(page)

    p = open_deck(DECK, viewport=SIZE, before=prepare, theme=NATIVE_THEME if native else None)
    p.wait_for_selector("#stage .slide .mermaid svg")
    if native:
        p.wait_for_function("document.getElementById('native-css')?.dataset.ready")
    return p


def stage_picture(p):
    """The first slide as the presented stage shows it, 1:1 in the 1920 x 1080 window."""
    p.keyboard.press("F5")
    p.wait_for_function("document.querySelector('.deck-root').classList.contains('presenting')")
    p.mouse.move(960, 540)  # away from the edges, where the show's controls appear
    p.wait_for_timeout(800)  # the fade transition onto the first slide ends
    shot = Image.open(io.BytesIO(p.screenshot())).convert("RGB")
    p.keyboard.press("Escape")
    return shot


def mean_difference(a, b):
    """The mean absolute difference of two equal-sized pictures, averaged over R, G and B."""
    assert a.size == b.size, (a.size, b.size)
    return sum(ImageStat.Stat(ImageChops.difference(a, b)).mean) / 3


@THEMES
def test_the_app_draws_each_slide_as_the_stage_does(open_deck, rig, browser, native):
    asked = []

    def as_the_app_window(page):
        # the app window's injected script marks the page; the app's route answers here
        page.add_init_script("window.skydeAppWindow = true")
        page.route(
            "**/api/app/stills*",
            lambda route: (
                asked.append(json.loads(route.request.post_data)),
                route.fulfill(json={"ok": True, "path": "/tmp/talk.pdf"}),
            ),
        )

    p = open_presentable(open_deck, rig, native, before=as_the_app_window)
    stage = stage_picture(p)
    with p.expect_request(lambda r: "/api/app/stills" in r.url and '"pdf"' in r.post_data) as sent:
        export_row(p, "pdf")
    request = sent.value.post_data_json
    assert (request["form"], request["width"], request["height"], request["count"]) == (
        "pdf",
        1920,
        1080,
        1,
    )
    q = browser.new_page(viewport=SIZE)
    q.set_content(request["document"])
    q.evaluate("async () => { await window.skydeStills.ready; await window.skydeStills.show(0) }")
    drawn = Image.open(io.BytesIO(q.screenshot())).convert("RGB")
    q.close()
    assert mean_difference(drawn, stage) < MOST_MEAN_DIFFERENCE


@THEMES
def test_the_printed_sheet_shows_each_slide_as_the_stage_does(open_deck, rig, native):
    p = open_presentable(open_deck, rig, native)
    stage = stage_picture(p)
    p.evaluate("window.print = () => { window.__printed = true }")
    export_row(p, "pdf")
    p.wait_for_function("window.__printed === true")
    p.emulate_media(media="print")
    page = p.locator("#print-root .page").first
    assert page.bounding_box() == {"x": 0, "y": 0, **SIZE}
    printed = Image.open(io.BytesIO(page.screenshot())).convert("RGB")
    assert mean_difference(printed, stage) < MOST_MEAN_DIFFERENCE


@THEMES
def test_the_slide_picture_shows_the_slide_as_the_stage_does(open_deck, rig, native):
    p = open_presentable(open_deck, rig, native)
    stage = stage_picture(p)
    with p.expect_download() as dl:
        export_row(p, "images")
    with zipfile.ZipFile(dl.value.path()) as z:
        picture = Image.open(io.BytesIO(z.read("slide-001.png"))).convert("RGB")
    assert mean_difference(picture, stage) < MOST_MEAN_DIFFERENCE


@THEMES
def test_in_the_app_the_slide_images_are_the_apps_pictures_at_the_decks_size(
    open_deck, rig, native
):
    picture = io.BytesIO()
    Image.new("RGB", (1920, 1080), "#2a9d8f").save(picture, "PNG")
    png = base64.b64encode(picture.getvalue()).decode()

    def as_the_app_window(page):
        page.add_init_script("window.skydeAppWindow = true")
        page.route(
            "**/api/app/stills*",
            lambda route: route.fulfill(json={"ok": True, "pngs": [png]}),
        )

    p = open_presentable(open_deck, rig, native, before=as_the_app_window)
    with p.expect_download() as dl:
        with p.expect_request(lambda r: "/api/app/stills" in r.url) as sent:
            export_row(p, "images")
    request = sent.value.post_data_json
    assert (request["form"], request["pixels"], request["count"]) == ("png", [1920, 1080], 1)
    with zipfile.ZipFile(dl.value.path()) as z:
        assert z.read("slide-001.png") == picture.getvalue()  # the app's picture, unchanged
