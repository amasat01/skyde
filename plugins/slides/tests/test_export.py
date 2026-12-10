"""Exports: .pptx, PDF, handout PDF, self-contained HTML, notebook, slide images and markdown."""

import base64
import io
import json
import pathlib
import re
import zipfile

import jsonschema
import pypdf
import pytest
from helpers import PNG, VIEW, connect, export_row, ready, until
from PIL import Image
from pptx import Presentation
from pptx.enum.dml import MSO_FILL
from pptx.enum.shapes import MSO_SHAPE_TYPE
from pptx.shapes.autoshape import Shape

PPTX_ROUNDTRIP_DECK = """# One
```{code-cell} python
:id: a
:x: 5
:y: 30
:w: 50
:h: 40
png
```
<!-- remember the demo -->

---

# Two
Some **bold** text
"""

# nbformat 4's own JSON schema (from the nbformat project): the independent oracle for .ipynb
NOTEBOOK_SCHEMA = json.loads(
    (pathlib.Path(__file__).parent / "nbformat.v4.schema.json").read_text()
)


def test_export_pptx_round_trips_titles_notes_code_and_outputs(open_deck, tmp_path):
    p = open_deck(PPTX_ROUNDTRIP_DECK, **VIEW)
    connect(p)
    posted = []
    p.on(
        "request",
        lambda r: "/plugins/slides/api/export" in r.url and posted.append(r.post_data_json),
    )
    p.click(".cell[data-cell=a] .cm-content")
    p.keyboard.press("ControlOrMeta+Enter")
    p.wait_for_selector(".cell[data-cell=a][data-status=ok] .out img")
    with p.expect_download() as dl:
        export_row(p, "pptx")
    out = tmp_path / "x.pptx"
    dl.value.save_as(out)
    assert dl.value.suggested_filename == "talk.pptx"
    prs = Presentation(str(out))
    s1, s2 = prs.slides
    notes = s1.notes_slide.notes_text_frame
    assert len(prs.slides) == 2 and notes is not None and notes.text == "remember the demo"
    # each slide's title is a shape of its own and the body text another
    texts = [
        [sh.text_frame.text for sh in s.shapes if isinstance(sh, Shape) and sh.has_text_frame]
        for s in (s1, s2)
    ]
    assert "One" in texts[0] and "Two" in texts[1]
    assert any("bold" in text for text in texts[1])
    assert any(
        isinstance(sh, Shape)
        and sh.has_text_frame
        and sh.text_frame.text == "png"
        # the code keeps the stage's code font, the one the page posted
        and sh.text_frame.paragraphs[0].runs[0].font.name == posted[0]["spec"]["fonts"]["code"]
        for sh in s1.shapes
    )  # the code box
    assert any(
        sh.shape_type == MSO_SHAPE_TYPE.PICTURE for sh in s1.shapes
    )  # the image output of the run
    assert p.errors == []


PPTX_BUTTON_DECK = (
    "# X\n"
    "::: icon {#i x=10 y=30 w=8 h=14 name=star}\n"
    ":::\n"
    "::: block {#m x=30 y=30 w=40 h=40}\n"
    "```mermaid\n"
    "graph TD; A[Start]-->B[End]\n"
    "```\n"
    ":::\n"
    "```{gauges}\n"
    ":x: 75\n"
    ":y: 30\n"
    "```\n"
    '::: shape {#g x=10 y=60 w=20 h=15 kind=rect fill="linear-gradient(90deg, var(--accent1), '
    'color-mix(in srgb, var(--accent2) 50%, white))"}\n'
    ":::\n"
)


def test_a_slow_diagram_library_and_icon_set_still_export_as_pictures(open_deck):
    held = []

    def hold(pg):
        pg.clock.install()  # time moves only when the test says so: no real wait for a slow load
        pg.route("**/vendor/mermaid.js*", lambda route: held.append(route))
        pg.route("**/vendor/icons.json*", lambda route: held.append(route))

    p = ready(open_deck(PPTX_BUTTON_DECK, before=hold, **VIEW))
    exports = []
    p.on("request", lambda r: "/plugins/slides/api/export" in r.url and exports.append(r))
    export_row(p, "pptx")
    until(lambda: len(held) == 2)  # both libraries were asked for and are held back
    p.clock.fast_forward(60_000)  # far past any deadline the export might keep for a load
    p.evaluate("0")  # a round trip: the timers that fired have run their callbacks
    assert not exports  # the export is still waiting for the pictures
    with p.expect_request("**/plugins/slides/api/export*", timeout=30000) as sent:
        for route in held:
            route.continue_()
    items = {
        i.get("id") or i["type"]: i for i in sent.value.post_data_json["spec"]["slides"][0]["items"]
    }
    assert items["i"]["pic"].startswith("data:image/png;base64,")
    assert items["m"]["pic"].startswith("data:image/png;base64,")


def test_export_sends_rendered_icon_and_diagram_pictures(open_deck):
    p = ready(open_deck(PPTX_BUTTON_DECK, **VIEW))
    seen = []

    def grab(route):
        seen.append(json.loads(route.request.post_data))
        route.continue_()

    p.route("**/plugins/slides/api/export*", grab)
    with p.expect_download() as dl:
        export_row(p, "pptx")
    until(lambda: seen)
    items = {i.get("id") or i["type"]: i for i in seen[0]["spec"]["slides"][0]["items"]}
    assert (
        items["i"]["pic"].startswith("data:image/png;base64,")
        and items["m"]["pic"].startswith("data:image/png;base64,")
        and not items["gauges"].get("pic")
        and seen[0]["spec"]["panel"].startswith("#")
    )
    for k in ("i", "m"):  # the pictures are not blank: some opaque pixels, more than one colour
        im = Image.open(io.BytesIO(base64.b64decode(items[k]["pic"].split(",", 1)[1]))).convert(
            "RGBA"
        )
        px = list(zip(*[iter(im.tobytes())] * 4))
        assert im.size[0] > 8 and any(c[3] > 0 for c in px) and len(set(px)) > 1, k
    fill = items["g"]["opts"]["fill"]
    assert (
        "var(" not in fill and "color-mix" not in fill and fill.count("#") == 2
    )  # theme stops are literal hex
    prs = Presentation(dl.value.path())
    kinds = [s.shape_type for s in prs.slides[0].shapes]
    assert (
        any(
            isinstance(s, Shape)
            and s.shape_type == MSO_SHAPE_TYPE.AUTO_SHAPE
            and s.fill.type == MSO_FILL.GRADIENT
            for s in prs.slides[0].shapes
        )
        and kinds.count(MSO_SHAPE_TYPE.PICTURE) == 2
        and any(
            isinstance(s, Shape) and s.has_text_frame and s.text_frame.text == "Live gauges"
            for s in prs.slides[0].shapes
        )
    )


def test_the_pptx_post_carries_the_stage_look_the_half_reads(open_deck):
    p = ready(open_deck(PPTX_BUTTON_DECK, **VIEW))
    seen = []

    def grab(route):
        seen.append(json.loads(route.request.post_data))
        route.continue_()

    p.route("**/plugins/slides/api/export*", grab)
    with p.expect_download():
        export_row(p, "pptx")
    until(lambda: seen)
    spec = seen[0]["spec"]
    hex6 = re.compile(r"#[0-9a-f]{6}", re.I)
    assert (
        hex6.fullmatch(spec["bg"]) and hex6.fullmatch(spec["fg"]) and hex6.fullmatch(spec["panel"])
    )
    assert set(spec["hl"]) == {"keyword", "string", "number", "comment", "func", "type"}
    assert all(hex6.fullmatch(colour) for colour in spec["hl"].values())
    assert set(spec["fonts"]) == {"head", "body", "code"}
    # text sizes scale from the stage's width: the page posts the size its stage is laid out at
    laid_out = p.evaluate(
        "(s => ({w: s.offsetWidth, h: s.offsetHeight}))(document.getElementById('stage'))"
    )
    assert spec["stage"] == laid_out
    # a family name, not a stack: no comma, no quotes; and a font a .pptx can name, never a CSS
    # keyword the browser resolves (the chrome's stacks open with system-ui and ui-monospace)
    browser_picks = {"system-ui", "ui-monospace", "ui-sans-serif", "monospace", "sans-serif"}
    browser_picks |= {"-apple-system", "blinkmacsystemfont"}
    assert all(name and not re.search(r"[,\"']", name) for name in spec["fonts"].values())
    assert not {name.lower() for name in spec["fonts"].values()} & browser_picks, spec["fonts"]


PRINT_DECK = "# One\n```{code-cell} python\n:id: a\nstream\n```\n\n---\n\n# Two\nsecond slide\n"


@pytest.mark.chromium_only
def test_export_pdf_prints_one_page_per_slide_with_outputs(open_deck, tmp_path):
    p = open_deck(PRINT_DECK)
    connect(p)
    p.click(".cell .run")
    p.wait_for_selector(".cell[data-status=ok] .out pre")
    p.evaluate(
        (
            "window.print = () => { window.__pages = document.querySelectorAll('#print-root "
            ".page').length }"
        )
    )
    export_row(p, "pdf")
    assert p.evaluate("window.__pages") == 2
    assert "hello" in p.inner_text("#print-root .page .out")
    pdf = p.pdf(
        path=str(tmp_path / "export.pdf"), width="1920px", height="1080px", print_background=True
    )
    assert (
        pdf.count(b"/Type /Page\n") + pdf.count(b"/Type /Page ") + pdf.count(b"/Type/Page") >= 2
        or pdf.count(b"/Page") >= 2
    )


@pytest.mark.chromium_only
@pytest.mark.parametrize(
    "deck",
    [
        "# One\n```{code-cell} python\n:id: a\n:x: 5\n:y: 25\n:w: 80\n:h: 40\nx = 1\n```\n",
        "---\nlayout: code\n---\n# One\n```{code-cell} python\n:id: a\nx = 1\n```\n",
    ],
    ids=["placed", "code-layout"],
)
def test_the_static_code_of_an_export_fills_its_slot_like_the_live_cell(open_deck, deck):
    p = open_deck(deck, **VIEW)
    p.evaluate("window.print = () => {}")
    export_row(p, "pdf")
    p.emulate_media(media="print")
    slot = p.locator("#print-root .page .slot[data-for]").bounding_box()
    # the code's frame, as live: a cell box holding the code (and its output, export.js)
    code = p.locator("#print-root .page .slot[data-for] > .cell").bounding_box()
    assert abs(code["height"] - slot["height"]) < 2 and abs(code["width"] - slot["width"]) < 2


def test_the_static_code_of_an_export_wears_the_live_cells_syntax_colours(open_deck):
    deck = "# One\n```{code-cell} python\n:id: a\n:x: 5\n:y: 25\n:w: 80\n:h: 40\n"
    deck += "def f():\n    return 'x'  # note\n```\n"
    p = open_deck(deck, **VIEW)
    p.wait_for_selector(".slide .cm-content")
    p.evaluate("window.print = () => {}")
    export_row(p, "pdf")
    p.wait_for_selector("#print-root .page pre.static", state="attached")
    colour_of = """([root, word]) => {
        const span = [...document.querySelectorAll(root + ' span')]
          .find((s) => s.children.length === 0 && s.textContent === word);
        return span && getComputedStyle(span).color;
    }"""
    for word in ["def", "'x'", "# note"]:  # the oracle: the live cell's own CodeMirror rendering
        live = p.evaluate(colour_of, [".slide .cm-content", word])
        assert live and p.evaluate(colour_of, ["#print-root pre.static", word]) == live, word
    assert p.inner_text("#print-root pre.static") == "def f():\n    return 'x'  # note"


def test_export_html_is_self_contained(open_deck, browser, tmp_path):
    p = open_deck(PRINT_DECK)
    connect(p)
    p.click(".cell .run")
    p.wait_for_selector(".cell[data-status=ok] .out pre")
    with p.expect_download() as dl:
        export_row(p, "html")
    path = tmp_path / "export.html"
    dl.value.save_as(path)
    text = path.read_text(encoding="utf-8")
    assert (
        dl.value.suggested_filename.endswith(".html")
        and "<script src" not in text
        and "http://127.0.0.1" not in text.replace("ws://", "")
    )
    q = browser.new_page(viewport={"width": 1600, "height": 900})
    reqs = []
    q.on("request", lambda r: reqs.append(r.url))
    q.goto(f"file://{path}")
    q.wait_for_selector(".page .slide")
    q.wait_for_load_state("networkidle")  # every request the file makes has been made
    assert (
        q.locator(".page").count() == 2
        and "hello" in q.inner_text(".page .out")
        and "second slide" in q.inner_text(".page:nth-child(2)")
    )
    assert all(u.startswith("file:") or u.startswith("data:") for u in reqs), reqs
    q.close()


FROZEN_DECK = """# Title slide
Intro **text**
```{code-cell} python
:id: a
print(1)
```
```{code-cell} python
:id: h
:show: none
secret = 1
```
<!-- note one -->

---

# Second
second slide text
<!-- note two -->
"""


def stdout(cell, text):
    """A saved stream event of `cell`, as the sidecar stores it."""
    return {"ev": "output", "cell": cell, "type": "stream", "ts": 1,
            "content": {"name": "stdout", "text": text}}  # fmt: skip


FROZEN_OUTPUTS = {
    "a": [
        stdout("a", "hello\n"),
        {"ev": "output", "cell": "a", "type": "display_data", "ts": 2,
         "content": {"data": {"image/png": PNG, "text/plain": "<img>"}, "metadata": {}}},
        {"ev": "output", "cell": "a", "type": "error", "ts": 3,
         "content": {"ename": "ValueError", "evalue": "bad", "traceback": ["ValueError: bad"]}},
    ],
    "h": [stdout("h", "secret output\n")],
}  # fmt: skip


def frozen_download(open_deck, key, deck=FROZEN_DECK):
    """Open `deck` with its saved outputs, export format `key`; return page and download."""
    p = open_deck(deck, outputs=FROZEN_OUTPUTS, **VIEW)
    p.wait_for_selector(".cell[data-cell=a] .out")
    with p.expect_download() as dl:
        export_row(p, key)
    return p, dl.value


def test_export_notebook_is_valid_nbformat_with_the_displayed_cells_and_outputs(open_deck):
    p, dl = frozen_download(open_deck, "ipynb")
    nb = json.loads(pathlib.Path(dl.path()).read_text())
    jsonschema.validate(nb, NOTEBOOK_SCHEMA)
    kinds = [c["cell_type"] for c in nb["cells"]]
    assert dl.suggested_filename == "talk.ipynb" and kinds == ["markdown", "code", "markdown"]
    first, code, last = nb["cells"]
    assert "# Title slide" in first["source"] and "Intro **text**" in first["source"]
    assert "code-cell" not in first["source"] and "second slide text" in last["source"]
    assert code["source"].strip() == "print(1)"
    stream, image, error = code["outputs"]
    assert (stream["output_type"], stream["name"], stream["text"]) == (
        "stream",
        "stdout",
        "hello\n",
    )
    assert image["output_type"] == "display_data" and image["data"]["image/png"] == PNG
    assert (error["ename"], error["evalue"]) == ("ValueError", "bad")
    assert "secret" not in json.dumps(nb)  # the hidden cell shows neither code nor output
    assert p.errors == []


def image_sizes(dl):
    """The names and pixel sizes of the PNGs in a slide-images zip."""
    with zipfile.ZipFile(dl.path()) as z:
        return {n: Image.open(io.BytesIO(z.read(n))).size for n in sorted(z.namelist())}


def test_export_slide_images_zip_has_one_full_hd_png_per_slide(open_deck):
    p, dl = frozen_download(open_deck, "images")
    assert image_sizes(dl) == {"slide-001.png": (1920, 1080), "slide-002.png": (1920, 1080)}
    with zipfile.ZipFile(dl.path()) as z:
        shown = Image.open(io.BytesIO(z.read("slide-001.png"))).convert("RGB")
    colours = shown.resize((96, 54)).getcolors(5184)
    assert colours is not None and len(colours) > 3  # text and the output are drawn
    assert p.errors == []


def test_export_slide_images_of_a_4k_deck_are_3840_by_2160(open_deck):
    deck = "---\nsize: 4k\n---\n" + FROZEN_DECK
    p, dl = frozen_download(open_deck, "images", deck)
    assert image_sizes(dl) == {"slide-001.png": (3840, 2160), "slide-002.png": (3840, 2160)}
    assert p.errors == []


def test_export_markdown_zip_has_the_deck_text_and_each_output_as_image_or_text(open_deck):
    p, dl = frozen_download(open_deck, "markdown")
    with zipfile.ZipFile(dl.path()) as z:
        names = sorted(z.namelist())
        text = z.read("talk.md").decode()
        picture = z.read("images/slide-1-cell-1-1.png")
    assert names == ["images/slide-1-cell-1-1.png", "talk.md"]
    assert picture == base64.b64decode(PNG)
    first, second = text.split("\n\n---\n\n")
    assert first.startswith("# Title slide\nIntro **text**\n\n```python\nprint(1)\n```")
    assert "```text\nhello\n```" in first and "![output](images/slide-1-cell-1-1.png)" in first
    assert "```text\nValueError: bad\n```" in first and "<!--\nnote one\n-->" in first
    assert "second slide text" in second and "<!--\nnote two\n-->" in second
    assert "secret" not in text and p.errors == []


@pytest.mark.chromium_only
def test_export_handout_pdf_has_one_page_per_slide_with_its_notes(open_deck):
    p = open_deck(FROZEN_DECK, outputs=FROZEN_OUTPUTS, **VIEW)
    p.wait_for_selector(".cell[data-cell=a] .out")
    p.evaluate("window.print = () => {}")
    export_row(p, "handout")
    notes = p.eval_on_selector_all(
        "#print-root .handout .handout-notes", "n => n.map(x => x.textContent)"
    )
    assert notes == ["note one", "note two"]
    assert p.locator("#print-root .handout .slot:not([data-hidden]) .out").count() == 1
    pdf = p.pdf(prefer_css_page_size=True, print_background=True)
    assert len(re.findall(rb"/Type\s*/Page(?![a-z])", pdf)) == 2
    reader = pypdf.PdfReader(io.BytesIO(pdf))
    box = reader.pages[0].mediabox
    assert (box.width, box.height) == (1440, 1110)  # 1920 x 1480 px: slide plus notes
    shown = "".join("".join(page.extract_text() for page in reader.pages).split())
    assert all(t in shown for t in ("Titleslide", "secondslidetext", "noteone", "notetwo"))
    assert "secret" not in shown


def test_the_pptx_post_carries_the_code_font_chosen_in_settings(open_deck):
    def chosen(pg):
        pg.add_init_script("localStorage.setItem('skyde.code-font', 'Monaco')")

    p = ready(open_deck(PPTX_BUTTON_DECK, before=chosen, **VIEW))
    seen = []

    def grab(route):
        seen.append(json.loads(route.request.post_data))
        route.continue_()

    p.route("**/plugins/slides/api/export*", grab)
    with p.expect_download():
        export_row(p, "pptx")
    until(lambda: seen)
    assert seen[0]["spec"]["fonts"]["code"] == "Monaco"
