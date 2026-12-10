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
import pathlib
import zipfile

import pytest
from helpers import connect, export_row
from pictures import png_bytes
from PIL import Image, ImageChops, ImageStat
from test_media import media_event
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


def open_presentable(open_deck, rig, native, before=None, deck=DECK, ready=".mermaid svg"):
    """The deck beside its two pictures, opened in a 1920 x 1080 window.

    `native` opens it in a native docs theme (test_native.py's); `before` gets the page before
    it loads; `deck` replaces the deck, `ready` what its stage shows once drawn.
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

    p = open_deck(deck, viewport=SIZE, before=prepare, theme=NATIVE_THEME if native else None)
    p.wait_for_selector(f"#stage .slide {ready}")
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


def as_the_app_window(page):
    """Run the page as in the app window, with the app's stills route answering here.

    The app window's injected script marks the page; the route replies as if the PDF was saved.
    """
    page.add_init_script("window.skydeAppWindow = true")
    page.route(
        "**/api/app/stills*",
        lambda route: route.fulfill(json={"ok": True, "path": "/tmp/talk.pdf"}),
    )


def mean_difference(a, b):
    """The mean absolute difference of two equal-sized pictures, averaged over R, G and B."""
    assert a.size == b.size, (a.size, b.size)
    return sum(ImageStat.Stat(ImageChops.difference(a, b)).mean) / 3


@THEMES
def test_the_app_draws_each_slide_as_the_stage_does(open_deck, rig, browser, native):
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

    def as_the_app_window_drawing(page):
        page.add_init_script("window.skydeAppWindow = true")
        page.route(
            "**/api/app/stills*",
            lambda route: route.fulfill(json={"ok": True, "pngs": [png]}),
        )

    p = open_presentable(open_deck, rig, native, before=as_the_app_window_drawing)
    with p.expect_download() as dl:
        with p.expect_request(lambda r: "/api/app/stills" in r.url) as sent:
            export_row(p, "images")
    request = sent.value.post_data_json
    assert (request["form"], request["pixels"], request["count"]) == ("png", [1920, 1080], 1)
    with zipfile.ZipFile(dl.value.path()) as z:
        assert z.read("slide-001.png") == picture.getvalue()  # the app's picture, unchanged


# a cell whose output has its own box, and a second slide to stand on while exporting
OUTPUT_DECK = """# One
```{code-cell} python
:id: a
:x: 4
:y: 22
:w: 48
:h: 60
png
```

```{output} a
:x: 54
:y: 22
:w: 42
:h: 35
```

---

# Two
two
"""


def stills_document(p):
    """The document of the PDF the page asks the app to draw (File > Export > PDF)."""
    with p.expect_request(lambda r: "/api/app/stills" in r.url and '"pdf"' in r.post_data) as sent:
        export_row(p, "pdf")
    return sent.value.post_data_json["document"]


@THEMES
def test_an_output_in_its_box_is_exported_while_another_slide_is_shown(
    open_deck, rig, browser, native
):
    p = open_presentable(open_deck, rig, native, as_the_app_window, deck=OUTPUT_DECK, ready=".cell")
    connect(p)
    p.click(".cell .run")
    p.wait_for_selector("[data-output=a] .out img")
    drawn = p.get_attribute("[data-output=a] .out img", "src")  # the picture the cell drew
    p.evaluate("location.hash = '#/2'")
    p.wait_for_function("!document.querySelector('#stage [data-output=a]')")
    q = browser.new_page(viewport=SIZE)
    q.set_content(stills_document(p))
    shown = q.eval_on_selector_all(
        ".deck-print .page:first-child [data-output=a] .out img", "(i) => i.map((e) => e.src)"
    )
    q.close()
    assert shown == [drawn]


@THEMES
def test_the_app_is_handed_a_page_only_once_its_pictures_are_decoded(
    open_deck, rig, browser, native
):
    # the app captures a page as soon as show(i) resolves, and WebKit may decode a picture that
    # was hidden again when it is shown: show(i) must wait for its page's pictures
    p = open_presentable(open_deck, rig, native, as_the_app_window, deck=OUTPUT_DECK, ready=".cell")
    connect(p)
    p.click(".cell .run")
    p.wait_for_selector("[data-output=a] .out img")
    q = browser.new_page(viewport=SIZE)
    q.set_content(stills_document(p))
    q.evaluate("window.skydeStills.ready")
    q.evaluate(
        """() => {
          window.decoding = [];  // each picture's decode, settled by the test
          HTMLImageElement.prototype.decode = () => new Promise((done) => decoding.push(done));
          window.shown = false;
          window.skydeStills.show(0).then(() => (window.shown = true));
        }"""
    )
    q.wait_for_timeout(300)
    waiting = q.evaluate("[window.shown, window.decoding.length]")
    pictures = q.eval_on_selector(
        ".deck-print .page", "(page) => page.querySelectorAll('img').length"
    )
    q.evaluate("window.decoding.forEach((done) => done())")
    q.wait_for_function("window.shown")
    q.close()
    assert pictures >= 1 and waiting == [False, pictures]  # the cell's output among them


CODE_DECK = """# Code
```{code-cell} python
:id: a
:x: 4
:y: 22
:w: 44
:h: 60
x = 1
```
```{code-cell} python
:id: b
:code-size: 18
:x: 52
:y: 22
:w: 44
:h: 60
y = 2
```
"""


@THEMES
def test_exported_code_wears_the_live_cells_code_size_and_line_height(
    open_deck, rig, browser, native
):
    p = open_presentable(
        open_deck, rig, native, as_the_app_window, deck=CODE_DECK, ready=".cell .cm-content"
    )
    font = "(e) => [getComputedStyle(e).fontSize, getComputedStyle(e).lineHeight]"
    live = {c: p.eval_on_selector(f".cell[data-cell={c}] .cm-content", font) for c in "ab"}
    q = browser.new_page(viewport=SIZE)
    q.set_content(stills_document(p))
    exported = {c: q.eval_on_selector(f".page [data-for={c}] pre.static", font) for c in "ab"}
    q.close()
    assert exported == live and live["b"][0] == "18px"


# a video made in the page: half a second of a canvas painted pure red, as the browser records it
RED_VIDEO = """async () => {
  const canvas = Object.assign(document.createElement("canvas"), { width: 64, height: 36 });
  const paint = canvas.getContext("2d");
  paint.fillStyle = "rgb(255, 0, 0)";
  paint.fillRect(0, 0, 64, 36);
  const recorder = new MediaRecorder(canvas.captureStream(10)), parts = [];
  recorder.ondataavailable = (e) => parts.push(e.data);
  recorder.start();
  for (let i = 0; i < 5; i++) {
    paint.fillRect(0, 0, 64, 36);
    await new Promise((later) => setTimeout(later, 100));
  }
  const stopped = new Promise((done) => (recorder.onstop = done));
  recorder.stop();
  await stopped;
  const bytes = new Uint8Array(await new Blob(parts).arrayBuffer());
  let text = "";
  for (const byte of bytes) text += String.fromCharCode(byte);
  return [recorder.mimeType, btoa(text)];
}"""

# the centre pixel of the picture `img` as [r, g, b]
CENTRE_PIXEL = """(img) => {
  const canvas = Object.assign(document.createElement("canvas"), {
    width: img.naturalWidth,
    height: img.naturalHeight,
  });
  const paint = canvas.getContext("2d");
  paint.drawImage(img, 0, 0);
  const [r, g, b] = paint.getImageData(img.naturalWidth >> 1, img.naturalHeight >> 1, 1, 1).data;
  return [r, g, b];
}"""

# the opacity (0-255) of the top-left pixel of the picture `img`
CORNER_ALPHA = """(img) => {
  const canvas = Object.assign(document.createElement("canvas"), {
    width: img.naturalWidth,
    height: img.naturalHeight,
  });
  const paint = canvas.getContext("2d");
  paint.drawImage(img, 0, 0);
  return paint.getImageData(0, 0, 1, 1).data[3];
}"""

MEDIA_DECK = """# Here

---

# Clip
```{media} clip*
:x: 10
:y: 25
:w: 50
:h: 50
```
"""


def test_a_video_is_exported_as_its_first_frame_from_a_slide_not_yet_shown(open_deck, rig, browser):
    p = open_deck(MEDIA_DECK, before=as_the_app_window, viewport=SIZE)
    p.wait_for_selector("#stage .slide")
    mime, video = p.evaluate(RED_VIDEO)
    p.route(
        "**/media/s/clip.video*",
        lambda route: route.fulfill(body=base64.b64decode(video), content_type=mime),
    )
    p.host_event(media_event("clip.video", 1, "video"))
    q = browser.new_page(viewport=SIZE)
    q.set_content(stills_document(p))  # from slide 1: the video's slide was never shown
    frame = q.locator(".page [data-media] img")
    source, (r, g, b) = frame.get_attribute("src"), frame.evaluate(CENTRE_PIXEL)
    corner = frame.evaluate(CORNER_ALPHA)
    masked = frame.evaluate("(img) => getComputedStyle(img).webkitMaskImage")
    q.close()
    assert source.startswith("data:image/png") and r > 200 and g < 60 and b < 60
    # shaped as the stage shapes the video, in its own pixels: the app's PDF drawing paints a
    # CSS-masked picture black. In a 64 px frame the fade (28/1400 of the width) is about a pixel,
    # so the corner pixel keeps a little of its cover: under an eighth opaque
    assert corner < 255 / 8 and masked == "none"


QR_DECK = """---
logo: logo.png
---
# Scan
```{qr}
:url: https://example.org/talk
:logo: deck
:x: 30
:y: 20
:w: 40
:h: 60
```
"""


def test_a_qr_code_with_an_address_is_exported_with_its_logo_carried(open_deck, rig, browser):
    rig.set_deck(QR_DECK)
    pathlib.Path(rig.path).with_name("logo.png").write_bytes(png_bytes(8, 8))
    p = open_deck(QR_DECK, before=as_the_app_window, viewport=SIZE)
    p.wait_for_selector("#stage .slot[data-qr]")
    q = browser.new_page(viewport=SIZE)
    q.set_content(stills_document(p))
    slot = q.locator(".page .slot[data-qr]")
    drawn = slot.locator(".qrlive svg").count(), slot.locator(".qrph").count()
    logo = slot.locator("svg image").get_attribute("href")
    q.close()
    assert drawn == (1, 0) and logo.startswith("data:image/png")


GRADIENT_QR_DECK = QR_DECK.replace(
    "logo: logo.png", "logo: logo.png\nqr: style=dots fg=linear-gradient(135deg, #52E48A, #42C4BE)"
)


def test_a_qr_code_in_a_gradient_keeps_its_gradient_in_the_export(open_deck, rig, browser):
    # the modules are filled with url(#gradient), an element of the page, not a file to inline
    rig.set_deck(GRADIENT_QR_DECK)
    pathlib.Path(rig.path).with_name("logo.png").write_bytes(png_bytes(8, 8))
    p = open_deck(GRADIENT_QR_DECK, before=as_the_app_window, viewport=SIZE)
    p.wait_for_selector("#stage .slot[data-qr]")
    q = browser.new_page(viewport=SIZE)
    q.set_content(stills_document(p))
    painted = q.eval_on_selector_all(
        ".page .slot[data-qr] svg path",
        """(paths) => paths.map((path) => {
          const ref = /url\\("?#([^")]+)/.exec(getComputedStyle(path).fill);
          return ref ? document.getElementById(ref[1])?.tagName ?? "missing" : "solid";
        })""",
    )
    q.close()
    assert painted == ["linearGradient", "solid"]  # the modules, then the eyes


def test_an_export_says_it_is_under_way_until_it_is_saved(open_deck, rig):
    held = []  # the PDF's stills request, answered by the test
    preview = {"ok": True, "pngs": [base64.b64encode(png_bytes()).decode()]}

    def answer(route):
        if '"pdf"' in route.request.post_data:
            held.append(route)
        else:  # the Export page's preview picture
            route.fulfill(json=preview)

    def hold(page):
        page.add_init_script("window.skydeAppWindow = true")
        page.route("**/api/app/stills*", answer)

    p = open_deck("# One\none\n", before=hold, viewport=SIZE)
    p.wait_for_selector("#stage .slide")
    export_row(p, "pdf")
    p.wait_for_function("document.querySelector('#toast.on.busy')")
    for _ in range(100):  # the pages are prepared before the app is asked
        if held:
            break
        p.wait_for_timeout(200)  # Playwright hands over the route only while it runs
    under_way = p.text_content("#toast")
    held[0].fulfill(json={"ok": True, "path": "/tmp/talk.pdf"})
    p.wait_for_function("document.querySelector('#toast').textContent.startsWith('Saved to')")
    assert under_way == "Exporting PDF…" and not p.evaluate(
        "document.querySelector('#toast').classList.contains('busy')"
    )


# a placed cell whose printed text shows under its code, in the cell's own box (no output box)
PRINTED_DECK = """# Printed
```{code-cell} python
:id: a
:x: 2
:y: 36
:w: 94
:h: 54
:code-size: 12
stream
```
```{code-cell} python
:id: b
:show: code
:x: 2
:y: 10
:w: 40
:h: 20
stream
```

---

# Two
two
"""


@THEMES
def test_a_printed_output_under_its_code_is_exported_inside_the_cells_box(
    open_deck, rig, browser, native
):
    p = open_presentable(
        open_deck, rig, native, as_the_app_window, deck=PRINTED_DECK, ready=".cell"
    )
    connect(p)
    for cell in ("a", "b"):
        p.click(f".slot[data-for={cell}] .cell .run")
        p.wait_for_selector(f".slot[data-for={cell}] .cell[data-status=ok]")
    p.evaluate("location.hash = '#/2'")
    q = browser.new_page(viewport=SIZE)
    q.set_content(stills_document(p))
    q.evaluate("window.skydeStills.ready")
    hidden = q.eval_on_selector(  # cell b shows its code only, as on the stage
        ".deck-print .page [data-for=b]", "(slot) => slot.querySelector('.out')?.offsetHeight ?? 0"
    )
    found = q.evaluate(
        """() => {
          const page = document.querySelector('.deck-print .page'),
            out = page.querySelector('[data-for=a] .out'),
            slot = out?.closest('.slot, [data-for]'),
            box = (e) => e && (({top, bottom, height}) => ({top, bottom, height}))(
              e.getBoundingClientRect());
          return {text: out?.innerText ?? null, out: box(out), slot: box(slot)};
        }"""
    )
    q.close()
    assert found["text"] and "hello" in found["text"]
    assert found["out"]["height"] > 0 and found["out"]["bottom"] <= found["slot"]["bottom"] + 1
    assert hidden == 0
