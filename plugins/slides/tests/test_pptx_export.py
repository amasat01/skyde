"""Tests of the .pptx export, through the half's `slides/export`.

They check that titles, notes, pictures, code and outputs round-trip, and they cover items without a
native form, gradients, rotation and crop. python-pptx reads what the half wrote, independently of
the writer; the fidelity of the written XML to the page is pinned in the second half of the file.
"""

import base64
import io
import os
import shutil
import struct
import zipfile
import zlib
from pathlib import Path
from typing import Any

import pytest
from google_like_template import LAYOUT_NAMES, STAGE
from halfproc import Half, HalfError, StubHost
from pictures import png_bytes
from pptx import Presentation as _Presentation
from pptx.enum.dml import MSO_FILL
from pptx.enum.shapes import MSO_SHAPE_TYPE, PP_PLACEHOLDER
from pptx.util import Inches

# python-pptx's types give every shape its base class; the tests read the attributes of its kinds
Presentation: Any = _Presentation

PNG = base64.b64encode(
    b"\x89PNG\r\n\x1a\n"
    + b"".join(
        struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d))
        for t, d in [
            (b"IHDR", struct.pack(">IIBBBBB", 1, 1, 8, 2, 0, 0, 0)),
            (b"IDAT", zlib.compress(b"\x00\xff\x00\x00")),
            (b"IEND", b""),
        ]
    )
).decode()


PPTX_MIME = "application/vnd.openxmlformats-officedocument.presentationml.presentation"


@pytest.fixture
def build(tmp_path):
    """`build(spec, deck_dir, outputs=None)`: the .pptx bytes the half writes for a deck folder.

    The half's workspace is `tmp_path`; `deck_dir` lies in it and is named relative to it.
    """
    running = Half(StubHost(), workspace=str(tmp_path), state=tmp_path / "state")

    def ask(spec, deck_dir, outputs=None):
        params = {
            "kind": "pptx",
            "spec": spec,
            "outputs": outputs or {},
            "dir": os.path.relpath(deck_dir, tmp_path),
        }
        reply = running.call("slides/export", params)
        assert reply["type"] == PPTX_MIME
        return base64.b64decode(reply["bytes"])

    ask.running = running
    yield ask
    running.close()


def spec(template=""):
    def blk(t, **kw):
        return {
            "type": "block",
            "rect": {"x": 10, "y": 30, "w": 40, "h": 20},
            "text": t,
            "opts": kw,
        }

    return {
        "template": template,
        "slides": [
            {
                "notes": "say hello\nsecond line",
                "layout": "default",
                "items": [
                    {
                        "type": "md",
                        "stage": {"x": 5, "y": 5, "w": 90, "h": 20},
                        "images": [{"x": 60, "y": 40, "w": 20, "h": 30}],
                        ("text"): (
                            "# First title\n\nPlain **bold** and *italic* text\n- bullet one\n"
                            "![](sub/pic.png)"
                        ),
                    },
                    blk("styled", color="#ff0000", size="48"),
                ],
            },
            {
                "notes": "",
                "layout": "default",
                "items": [
                    {"type": "md", "stage": {"x": 5, "y": 5, "w": 90, "h": 10}, "text": "# Second"},
                    {
                        "type": "cell",
                        "id": "c",
                        "rect": {"x": 5, "y": 30, "w": 50, "h": 40},
                        "code": "print('hi')\n1 + 1",
                        "opts": {},
                    },
                    {
                        "type": "block",
                        "shape": True,
                        "rect": {"x": 60, "y": 30, "w": 20, "h": 20},
                        "text": "boxed",
                        "opts": {"kind": "ellipse", "fill": "#00b050"},
                    },
                    {
                        "type": "block",
                        "shape": True,
                        "rect": {"x": 60, "y": 60, "w": 20, "h": 0},
                        "text": "",
                        "opts": {"kind": "arrow"},
                    },
                ],
            },
        ],
    }


def test_build_roundtrips_titles_notes_picture_code_and_outputs(build, tmp_path):
    (tmp_path / "sub").mkdir()
    (tmp_path / "sub" / "pic.png").write_bytes(base64.b64decode(PNG))
    outs = {
        "c": [
            {"type": "stream", "content": {"name": "stdout", "text": "hi\n"}},
            {
                "type": "display_data",
                "content": {"data": {"image/png": PNG, "text/plain": "<img>"}},
            },
        ]
    }
    prs = Presentation(io.BytesIO(build(spec(), str(tmp_path), outs)))
    assert (
        len(prs.slides) == 2
        and (prs.slide_width, prs.slide_height) == (12192000, 6858000)
        or abs(prs.slide_width / prs.slide_height - 16 / 9) < 0.01
    )
    s1, s2 = prs.slides

    def texts(s):
        return [sh.text_frame.text for sh in s.shapes if sh.has_text_frame]

    assert (
        texts(s1)[0].splitlines()[0] == "First title"
        and "bold" in texts(s1)[0]
        and "• bullet one" in texts(s1)[0]
    )
    assert s1.notes_slide.notes_text_frame.text == "say hello\nsecond line"
    assert any(sh.shape_type == MSO_SHAPE_TYPE.PICTURE for sh in s1.shapes)  # the markdown image
    runs = [
        r
        for sh in s1.shapes
        if sh.has_text_frame and sh.text_frame.text == "styled"
        for p in sh.text_frame.paragraphs
        for r in p.runs
    ]
    assert str(runs[0].font.color.rgb) == "FF0000" and runs[0].font.size.pt == 24
    code = next(sh for sh in s2.shapes if sh.has_text_frame and "print('hi')" in sh.text_frame.text)
    assert (
        code.text_frame.paragraphs[0].runs[0].font.name == "Courier New"
        and "1 + 1" in code.text_frame.text
    )
    assert any(
        sh.shape_type == MSO_SHAPE_TYPE.PICTURE for sh in s2.shapes
    )  # the image output from the sidecar
    assert texts(s2).count("boxed") == 1 and any(
        sh.shape_type == MSO_SHAPE_TYPE.LINE for sh in s2.shapes
    )


def test_text_outputs_become_monospace_text_and_a_template_is_the_base(build, tmp_path):
    tpl = Presentation()
    tpl.slide_width, tpl.slide_height = 9144000, 5143500  # a 16:9 template of its own size
    tpl.slides.add_slide(tpl.slide_layouts[0])
    tpl.save(tmp_path / "base.pptx")
    outs = {"c": [{"type": "stream", "content": {"name": "stdout", "text": "result line\n"}}]}
    prs = Presentation(io.BytesIO(build(spec("base.pptx"), str(tmp_path), outs)))
    assert (
        len(prs.slides) == 2 and prs.slide_width == 9144000
    )  # its slide was dropped, its size and masters kept
    out = next(
        sh
        for sh in prs.slides[1].shapes
        if sh.has_text_frame and "result line" in sh.text_frame.text
    )
    assert out.text_frame.paragraphs[0].runs[0].font.name == "Courier New"
    # a template that is not where the deck says: refused by name, never a silent blank deck
    with pytest.raises(HalfError) as refused:
        build({"template": "../base.pptx", "slides": spec()["slides"][:1]}, str(tmp_path), None)
    assert refused.value.status == 400 and "../base.pptx" in str(refused.value)


def test_the_export_method_answers_a_pptx_and_refuses_a_broken_spec(build, tmp_path):
    call = build.running.call
    reply = call("slides/export", {"kind": "pptx", "spec": spec(), "outputs": {}})
    assert reply["type"] == PPTX_MIME
    assert len(Presentation(io.BytesIO(base64.b64decode(reply["bytes"]))).slides) == 2
    broken = {"kind": "pptx", "spec": {"slides": [{"items": [{"type": "cell"}]}]}}
    with pytest.raises(HalfError) as refused:
        call("slides/export", broken)
    assert refused.value.status == 400


def test_a_template_is_read_from_the_deck_folder_the_page_names(build, tmp_path):
    (tmp_path / "sub").mkdir()
    template = Presentation()
    template.slide_width = Inches(7)  # unlike the blank 16:9 deck an export starts from
    template.save(str(tmp_path / "sub" / "tpl.pptx"))
    made = build(spec("tpl.pptx"), str(tmp_path / "sub"))
    assert Presentation(io.BytesIO(made)).slide_width == Inches(7)


DATA_URL = "data:image/png;base64," + base64.b64encode(png_bytes(4, 4)).decode()


def box(x, y, w, h):
    return {"x": x, "y": y, "w": w, "h": h}


def shapes(build, tmp_path, items, **spec):
    (tmp_path / "pic.png").write_bytes(png_bytes(40, 30))
    prs = Presentation(
        io.BytesIO(
            build(
                {"slides": [{"notes": "", "layout": "default", "items": items}], **spec},
                str(tmp_path),
            )
        )
    )
    return list(prs.slides[0].shapes)


def item(t, rect=None, **kw):
    return {
        "type": t,
        "rect": rect,
        "text": "",
        "id": kw.pop("id", None),
        "opts": kw.pop("opts", {}),
        **kw,
    }


def test_items_without_a_native_form_are_labelled_placeholders_in_the_panel_colour(build, tmp_path):
    sh = shapes(
        build,
        tmp_path,
        [
            item("web", box(5, 10, 40, 30), **{"for": "/dash"}, opts={"port": "8050"}),
            item("web", box(50, 10, 40, 30), **{"for": "https://example.org/x"}),
            item("gauges", box(5, 50, 30, 20)),
            item("terminal", box(40, 50, 30, 20)),
            item("control", box(5, 75, 30, 10), opts={"var": "alpha"}),
            item("qr", box(40, 75, 15, 15), opts={"for": "remote"}),
            item("block", box(60, 50, 20, 20), text="```mermaid\ngraph TD; A-->B\n```\n", id="m"),
            item("block", box(60, 75, 8, 14), icon=True, id="i", opts={"name": "star"}),
        ],
        panel="#112233",
        fg="#ffffff",
    )
    texts = [s.text_frame.text for s in sh]
    assert texts == [
        "Live web view: :8050",
        "Live web view: https://example.org/x",
        "Live gauges",
        "Terminal",
        "Control: alpha",
        "QR code (live during the show)",
        "Diagram",
        "Icon: star",
    ]
    assert all(
        str(s.fill.fore_color.rgb) == "112233" and s.auto_shape_type is not None for s in sh
    ) and "graph TD" not in "".join(texts)
    assert (
        round(sh[0].left / 12192000 * 100) == 5 and round(sh[0].width / 12192000 * 100) == 40
    )  # at the item's rect


def test_pictures_the_page_rendered_replace_the_placeholders(build, tmp_path):
    sh = shapes(
        build,
        tmp_path,
        [
            item("qr", box(5, 10, 15, 15), pic=DATA_URL),
            item(
                "block", box(30, 10, 8, 14), icon=True, id="i", pic=DATA_URL, opts={"name": "star"}
            ),
            item(
                "block",
                box(50, 10, 30, 30),
                text="Before\n```mermaid\ngraph TD; A-->B\n```\n",
                id="m",
                pic=DATA_URL,
            ),
        ],
    )
    kinds = [s.shape_type for s in sh]
    assert (
        kinds.count(MSO_SHAPE_TYPE.PICTURE) == 3 and MSO_SHAPE_TYPE.TEXT_BOX in kinds
    )  # the text before the diagram stays text
    assert [s.text_frame.text for s in sh if s.shape_type == MSO_SHAPE_TYPE.TEXT_BOX] == ["Before"]


def test_gradient_fill_has_two_stops_and_the_angle_and_text_gradient_falls_back_to_the_first_stop(
    build, tmp_path
):
    def g(css):
        return item(
            "block", box(10, 10, 20, 20), shape=True, id="s", opts={"kind": "rect", "fill": css}
        )

    sh = shapes(
        build,
        tmp_path,
        [
            g("linear-gradient(90deg, #ff0000, #0000ff)"),
            g("linear-gradient(180deg, #00ff00 0%, #112233 100%)"),
            g("linear-gradient(to top, var(--accent1), #ffffff)"),
            item(
                "md",
                box(10, 40, 40, 10),
                text="Hello",
                opts={"color": "linear-gradient(90deg, #ab1234, #0000ff)"},
            ),
        ],
    )
    a, b, c, t = sh
    assert (
        a.fill.type == MSO_FILL.GRADIENT
        and [str(s.color.rgb) for s in a.fill.gradient_stops] == ["FF0000", "0000FF"]
        and a.fill.gradient_angle == 0
    )
    assert [str(s.color.rgb) for s in b.fill.gradient_stops] == [
        "00FF00",
        "112233",
    ] and b.fill.gradient_angle == 270  # css 180deg = downwards
    assert c.fill.type != MSO_FILL.GRADIENT  # one literal colour only: not a gradient
    assert str(t.text_frame.paragraphs[0].runs[0].font.color.rgb) == "AB1234"


def test_rotation_and_crop_are_native(build, tmp_path):
    sh = shapes(
        build,
        tmp_path,
        [
            item(
                "block",
                box(10, 10, 20, 20),
                shape=True,
                id="s",
                opts={"kind": "ellipse", "rotate": "30"},
            ),
            item("block", box(40, 10, 20, 15), text="turned", id="t", opts={"rotate": "-45"}),
            item(
                "block",
                box(10, 50, 30, 30),
                text="![](pic.png)",
                id="p",
                opts={"crop": "10,20,5,0", "rotate": "90"},
            ),
            item("block", box(60, 50, 20, 20), text="![](pic.png)", id="q", opts={}),
        ],
    )
    ell, txt, pic, plain = sh
    assert ell.rotation == 30 and txt.rotation == 315 and pic.rotation == 90 and plain.rotation == 0
    assert [
        round(v, 3) for v in (pic.crop_left, pic.crop_top, pic.crop_right, pic.crop_bottom)
    ] == [
        0.1,
        0.2,
        0.05,
        0.0,
    ] and plain.crop_left == 0


def test_opacity_is_native_for_pictures_and_filled_shapes_and_left_off_text_and_cells(
    build, tmp_path
):
    sh = shapes(
        build,
        tmp_path,
        [
            item(
                "block",
                box(10, 10, 20, 20),
                shape=True,
                id="s",
                opts={"fill": "#ff0000", "opacity": "40"},
            ),
            item("block", box(40, 10, 20, 20), text="![](pic.png)", id="p", opts={"opacity": "50"}),
            item("block", box(10, 50, 20, 10), text="words", id="t", opts={"opacity": "30"}),
            item("cell", box(40, 50, 20, 20), id="c", code="1", opts={"opacity": "0"}),
            item("block", box(70, 10, 20, 20), shape=True, id="u", opts={"fill": "#00ff00"}),
        ],
    )
    fill, pic, text, code, plain = sh
    alpha = fill._element.spPr.xpath("a:solidFill/a:srgbClr/a:alpha")
    assert [a.get("val") for a in alpha] == ["40000"]
    assert [a.get("amt") for a in pic._element.xpath(".//a:alphaModFix")] == ["50000"]
    assert not text._element.xpath(".//a:alpha | .//a:alphaModFix")
    assert not code._element.xpath(".//a:alpha | .//a:alphaModFix")
    assert not plain._element.xpath(".//a:alpha")


def test_connector_becomes_a_line_between_the_two_items(build, tmp_path):
    sh = shapes(
        build,
        tmp_path,
        [
            item("block", box(10, 40, 20, 12), text="a", id="a"),
            item("block", box(60, 40, 20, 12), text="b", id="b"),
            item(
                "block",
                None,
                shape=True,
                id="c",
                opts={"kind": "connector", "from": "a", "to": "b"},
            ),
        ],
    )
    c = sh[-1]
    assert (
        c.shape_type == MSO_SHAPE_TYPE.LINE
        and c.begin_x < c.end_x
        and abs(c.begin_x - 0.3 * 12192000) < 20000
        and abs(c.end_x - 0.6 * 12192000) < 20000
    )


def test_a_template_in_the_workspace_outside_the_deck_folder_is_the_base(build, tmp_path):
    # restated by the ruling of 2026-11-27: the export reads the templates the slide view reads,
    # the workspace among them, where it used to fall back to a blank 16:9 deck
    deck_dir = tmp_path / "deck"
    deck_dir.mkdir()
    old = Presentation()
    old.slide_width, old.slide_height = Inches(10), Inches(7.5)  # 4:3, unlike the blank 16:9 export
    old.save(tmp_path / "t.pptx")
    prs = Presentation(io.BytesIO(build({"template": "../t.pptx", "slides": []}, str(deck_dir))))
    assert (prs.slide_width, prs.slide_height) == (Inches(10), Inches(7.5))


# ---- fidelity to the page: what the written file carries of the deck as the page shows it

LOOK = {
    "fg": "#202020",
    "bg": "#fafafa",
    "panel": "#eeeeee",
    "fonts": {"head": "Georgia", "body": "Helvetica", "code": "Menlo"},
    "hl": {"keyword": "#aa0000", "string": "#00aa00", "number": "#0000aa", "comment": "#888888"},
}


def runs_of(shape):
    return [r for p in shape.text_frame.paragraphs for r in p.runs]


def colour_of(run):
    return str(run.font.color.rgb)


def test_headings_take_the_head_font_and_body_text_the_body_font_in_the_pages_colour(
    build, tmp_path
):
    sh = shapes(
        build,
        tmp_path,
        [item("md", box(5, 5, 90, 30), text="# Title\n\nBody **bold**")],
        **LOOK,
    )
    title, body, bold = runs_of(sh[0])
    # a theme font by role, so a template's own fonts apply; the colour is the page's text colour
    assert (title.font.name, title.font.bold, title.font.size.pt) == ("+mj-lt", True, 36)
    assert (body.font.name, bold.font.name) == ("+mn-lt", "+mn-lt")
    assert {colour_of(r) for r in (title, body, bold)} == {"202020"}


def test_a_deck_without_a_template_gets_the_pages_fonts_and_background(build, tmp_path):
    data = build({"slides": [], **LOOK}, str(tmp_path))
    with zipfile.ZipFile(io.BytesIO(data)) as z:
        theme = z.read("ppt/theme/theme1.xml").decode()
        master = z.read("ppt/slideMasters/slideMaster1.xml").decode()
    assert 'majorFont><a:latin typeface="Georgia"' in theme
    assert 'minorFont><a:latin typeface="Helvetica"' in theme
    assert '<a:srgbClr val="FAFAFA"/>' in master and '<a:dk1><a:srgbClr val="202020"/>' in theme


def test_code_is_set_in_the_code_font_with_its_syntax_in_colour(build, tmp_path):
    code = "def f(x):\n    return 'a' + 1  # note"
    sh = shapes(build, tmp_path, [item("cell", box(5, 5, 60, 30), id="c", code=code)], **LOOK)
    by_text = {r.text: r for r in runs_of(sh[0])}
    assert {r.font.name for r in by_text.values()} == {"Menlo"}
    assert colour_of(by_text["def"]) == "AA0000" and colour_of(by_text["return"]) == "AA0000"
    assert colour_of(by_text["'a'"]) == "00AA00" and colour_of(by_text["1"]) == "0000AA"
    assert colour_of(by_text["# note"]) == "888888" and by_text["# note"].font.italic
    assert by_text["f"].font.color.rgb is not None  # a function being defined has its own colour


def test_code_without_the_pages_syntax_colours_gets_the_ones_for_its_text_colour(build, tmp_path):
    def keyword(fg):
        sh = shapes(build, tmp_path, [item("cell", box(5, 5, 60, 30), id="c", code="if x:")], fg=fg)
        return colour_of(runs_of(sh[0])[0])

    assert keyword("#111111") == "B3340A" and keyword("#f0f0f0") == "FF9A6C"


def test_code_is_not_read_as_markup_and_keeps_its_blank_lines(build, tmp_path):
    sh = shapes(
        build, tmp_path, [item("cell", box(5, 5, 60, 30), id="c", code="a = x**2 + y**2\n\nb")]
    )
    paragraphs = [p.text for p in sh[0].text_frame.paragraphs]
    assert paragraphs == ["a = x**2 + y**2", "", "b"]


def test_a_code_box_takes_the_panel_colour(build, tmp_path):
    sh = shapes(build, tmp_path, [item("cell", box(5, 5, 60, 30), id="c", code="1")], **LOOK)
    assert str(sh[0].fill.fore_color.rgb) == "EEEEEE"


def test_a_fenced_block_in_text_is_code_in_colour_without_its_fence_lines(build, tmp_path):
    text = "Intro\n```python\nreturn 1\n```\nOutro"
    sh = shapes(build, tmp_path, [item("md", box(5, 5, 90, 40), text=text)], **LOOK)
    paragraphs = sh[0].text_frame.paragraphs
    assert [p.text for p in paragraphs] == ["Intro", "return 1", "Outro"]
    assert (
        paragraphs[1].runs[0].font.name == "Menlo" and colour_of(paragraphs[1].runs[0]) == "AA0000"
    )
    assert paragraphs[0].runs[0].font.name == "+mn-lt"


def test_text_output_is_shown_as_it_is_without_terminal_colour_codes(build, tmp_path):
    (tmp_path / "sub").mkdir(exist_ok=True)
    events = {
        "c": [
            {"type": "stream", "content": {"name": "stdout", "text": "# not a heading\n- x\n"}},
            {"type": "stream", "content": {"name": "stderr", "text": "\x1b[31mred\x1b[0m\n"}},
        ]
    }
    cell = item("cell", box(5, 5, 60, 40), id="c", code="1")
    data = build({"slides": [{"notes": "", "items": [cell]}]}, str(tmp_path), events)
    shape = list(Presentation(io.BytesIO(data)).slides[0].shapes)[-1]
    assert [p.text for p in shape.text_frame.paragraphs] == [
        "    # not a heading",
        "    - x",
        "    red",
    ]
    assert all(r.font.size.pt == 11 for r in runs_of(shape))


def test_an_arrow_has_its_head_and_a_shape_keeps_its_outline_colour_and_width(build, tmp_path):
    sh = shapes(
        build,
        tmp_path,
        [
            item(
                "block",
                box(10, 10, 30, 0),
                shape=True,
                id="a",
                opts={"kind": "arrow", "stroke": "#ff0000", "width": "8"},
            ),
            item(
                "block",
                box(10, 30, 20, 20),
                shape=True,
                id="s",
                opts={"kind": "rect", "fill": "#00ff00", "stroke": "#0000ff", "width": "4"},
            ),
            item("block", box(50, 30, 20, 20), shape=True, id="n", opts={"kind": "rect"}),
        ],
    )
    arrow, outlined, plain = sh
    assert [e.get("type") for e in arrow._element.xpath(".//a:ln/a:tailEnd")] == ["triangle"]
    assert arrow.line.width.pt == 6 and str(arrow.line.color.rgb) == "FF0000"
    assert outlined.line.width.pt == 3 and str(outlined.line.color.rgb) == "0000FF"
    assert plain.line.fill.type == MSO_FILL.BACKGROUND  # no stroke given: no line


def test_notes_go_on_a_notes_master_the_template_has_or_the_export_adds(build, tmp_path):
    notes_deck = {"slides": [{"notes": "one\n\ntwo", "layout": "default", "items": []}]}
    plain = Presentation(io.BytesIO(build(notes_deck, str(tmp_path))))
    assert plain.slides[0].notes_slide.notes_text_frame.text == "one\n\ntwo"
    tpl = Presentation()
    tpl.slides.add_slide(tpl.slide_layouts[0]).notes_slide  # a template that has a notes master
    tpl.save(tmp_path / "base.pptx")
    made = Presentation(io.BytesIO(build({"template": "base.pptx", **notes_deck}, str(tmp_path))))
    assert made.slides[0].notes_slide.notes_text_frame.text == "one\n\ntwo"
    assert len(made.slides) == 1 and made.slide_layouts.get_by_name("Title Slide") is not None


def test_a_picture_used_twice_is_stored_once(build, tmp_path):
    (tmp_path / "pic.png").write_bytes(png_bytes(40, 30))
    items = [item("block", box(5, 5, 20, 20), text="![](pic.png)", id=i) for i in "ab"]
    data = build({"slides": [{"notes": "", "items": items}]}, str(tmp_path))
    with zipfile.ZipFile(io.BytesIO(data)) as z:
        assert [n for n in z.namelist() if n.startswith("ppt/media/")] == ["ppt/media/image1.png"]
    assert len(Presentation(io.BytesIO(data)).slides[0].shapes) == 2


# ---- text size follows the slide's width; code is marked fixed pitch


def test_text_sizes_scale_with_the_template_slide_width(build, tmp_path):
    wide = {"type": "block", "rect": box(10, 10, 60, 20), "text": "title", "opts": {"size": "72"}}
    for width, points in ((Inches(13.333), 36.0), (Inches(10), 27.0)):
        template = Presentation()
        template.slide_width = width
        template.save(tmp_path / "base.pptx")
        sh = shapes(build, tmp_path, [wide], template="base.pptx")
        # the oracle: the page's 72 px on a 1920 px stage is the slide's own share of its width
        assert runs_of(sh[0])[0].font.size.pt == pytest.approx(points, abs=0.05)


def test_the_code_font_is_marked_fixed_pitch(build, tmp_path):
    sh = shapes(build, tmp_path, [item("cell", box(5, 5, 60, 30), id="c", code="x = 1")], **LOOK)
    latin = sh[0]._element.xpath(".//a:rPr/a:latin")
    assert latin and {e.get("typeface") for e in latin} == {"Menlo"}
    assert {e.get("pitchFamily") for e in latin} == {"49"}  # fixed pitch, modern family
    body = shapes(build, tmp_path, [item("block", box(5, 5, 60, 30), text="plain")], **LOOK)
    assert not body[0]._element.xpath(".//a:rPr/a:latin[@pitchFamily]")


# ---- the templates the export may read are those the slide view reads

TEMPLATE_NAME = "google-like.pptx"


def test_a_template_in_the_workspace_outside_the_deck_folder_is_the_base_of_the_export(
    build, tmp_path, google_like_template
):
    (tmp_path / "deck").mkdir()
    shutil.copy(google_like_template, tmp_path / TEMPLATE_NAME)
    oracle = Presentation(str(google_like_template))
    made = Presentation(
        io.BytesIO(build({"template": f"../{TEMPLATE_NAME}", "slides": []}, str(tmp_path / "deck")))
    )
    assert (made.slide_width, made.slide_height) == STAGE
    assert len(made.slide_layouts) == len(LAYOUT_NAMES)
    assert [layout.name for layout in made.slide_layouts] == [
        layout.name for layout in oracle.slide_layouts
    ]
    assert made.slide_master.name == oracle.slide_master.name


def test_a_template_in_the_assets_folder_of_the_workspace_is_read(
    build, tmp_path, google_like_template
):
    (tmp_path / "deck").mkdir()
    (tmp_path / "assets").mkdir()
    shutil.copy(google_like_template, tmp_path / "assets" / TEMPLATE_NAME)
    made = build({"template": f"../assets/{TEMPLATE_NAME}", "slides": []}, str(tmp_path / "deck"))
    assert Presentation(io.BytesIO(made)).slide_width == STAGE[0]


def test_a_template_the_deck_names_in_a_folder_of_its_own_is_read_as_the_slide_view_reads_it(
    build, tmp_path, google_like_template
):
    # the demo's layout: decks in a folder, the template in assets/templates/<name>/ beside it
    (tmp_path / "decks").mkdir()
    holder = tmp_path / "assets" / "templates" / "google-like"
    holder.mkdir(parents=True)
    shutil.copy(google_like_template, holder / TEMPLATE_NAME)
    named = f"../assets/templates/google-like/{TEMPLATE_NAME}"
    made = Presentation(
        io.BytesIO(build({"template": named, "slides": []}, str(tmp_path / "decks")))
    )
    oracle = Presentation(str(google_like_template))
    assert [layout.name for layout in made.slide_layouts] == [
        layout.name for layout in oracle.slide_layouts
    ]


def test_a_missing_template_is_refused_and_not_replaced_by_a_blank_deck(build, tmp_path):
    (tmp_path / "deck").mkdir()
    with pytest.raises(HalfError) as refused:
        build({"template": "gone.pptx", "slides": []}, str(tmp_path / "deck"))
    assert refused.value.status == 400
    assert "template gone.pptx: no such file from the deck's folder" in str(refused.value)
    # a deck that names no template keeps the blank 16:9 base
    blank = build({"slides": []}, str(tmp_path / "deck"))
    assert Presentation(io.BytesIO(blank)).slide_width == Inches(13.333)


# ---- layout boxes: slides on the template's layouts, text in its placeholders --------------------
# python-pptx reading the generated template and the written file is the oracle.


def on_generated_template(build, tmp_path, template, slides):
    """The presentation the half writes for `slides` on `template`, and the template as read."""
    shutil.copy(template, tmp_path / TEMPLATE_NAME)
    made = build({"template": TEMPLATE_NAME, "slides": slides}, str(tmp_path))
    return Presentation(io.BytesIO(made)), Presentation(str(template))


def text_item(role, text):
    return {"type": "md", "role": role, "text": text}


def placeholder_of(slide, kind):
    (found,) = [p for p in slide.placeholders if p.placeholder_format.type == kind]
    return found


def test_the_title_goes_into_the_layouts_title_placeholder(build, tmp_path, google_like_template):
    slides = [
        {"layout": "Title Only", "items": [text_item("title", "# Plain **bold** title")]},
        {"layout": "Title Slide", "items": [text_item("title", "# Opening")]},
    ]
    made, oracle = on_generated_template(build, tmp_path, google_like_template, slides)
    plain, opening = made.slides
    assert plain.slide_layout.name == "Title Only"
    assert plain.shapes.title.text == "Plain bold title"
    runs = plain.shapes.title.text_frame.paragraphs[0].runs
    assert [r.font.bold for r in runs] == [None, True, None]
    # the title layout's title is a centred title, which the slide's one keeps
    assert placeholder_of(opening, PP_PLACEHOLDER.CENTER_TITLE).text == "Opening"
    # no place of its own: the shape inherits the layout's frame
    layout_title = oracle.slide_layouts.get_by_name("Title Only").placeholders[0]
    assert plain.shapes.title._element.spPr.xfrm is None
    assert plain.shapes.title.left == layout_title.left
    assert plain.shapes.title.height == layout_title.height


def test_the_body_fills_the_body_placeholder_at_its_stage_place(
    build, tmp_path, google_like_template
):
    body = "- one\n  - nested\nplain *italic* and `code`"
    slides = [
        {"layout": "Title and Content", "items": [text_item("body", body)]},
        {
            "layout": "Title and Content",
            "items": [{**text_item("body", body), "stage": {"x": 10, "y": 20, "w": 50, "h": 40}}],
        },
        {"layout": "Title Slide", "items": [text_item("body", "A subtitle")]},
        {
            "layout": "Two Content",
            "items": [
                text_item("left", "left text"),
                {**text_item("right", "right text"), "stage": {"x": 55, "y": 25, "w": 40, "h": 60}},
            ],
        },
    ]
    made, oracle = on_generated_template(build, tmp_path, google_like_template, slides)
    inherited, moved, subtitle, columns = made.slides
    frame = inherited.placeholders[1]
    paragraphs = frame.text_frame.paragraphs
    assert [p.level for p in paragraphs] == [0, 1, 0]
    assert [r.text for r in paragraphs[2].runs] == ["plain ", "italic", " and ", "code"]
    assert [r.font.italic for r in paragraphs[2].runs] == [None, True, None, None]
    layout_body = oracle.slide_layouts.get_by_name("Title and Content").placeholders[1]
    assert frame._element.spPr.xfrm is None and frame.left == layout_body.left
    carried = moved.placeholders[1]
    assert (carried.left, carried.top, carried.width, carried.height) == (
        914400,
        1028700,
        4572000,
        2057400,
    )
    assert placeholder_of(subtitle, PP_PLACEHOLDER.SUBTITLE).text == "A subtitle"
    first, second = columns.placeholders[1], columns.placeholders[2]
    assert (first.text, second.text) == ("left text", "right text")
    layout_first = oracle.slide_layouts.get_by_name("Two Content").placeholders[1]
    assert first.left == layout_first.left and first._element.spPr.xfrm is None
    assert (second.left, second.top) == (5029200, 1285875)


def test_each_slide_uses_the_template_layout_of_its_layout_key(
    build, tmp_path, google_like_template
):
    keys = ["Title Only", "title", "default", "two-cols", "code", "section"]
    slides = [{"layout": key, "items": [text_item("title", "# T")]} for key in keys]
    made, _ = on_generated_template(build, tmp_path, google_like_template, slides)
    (tmp_path / "deck.md").write_text("# T\n")
    # the slide view's own answer for the aliases is the oracle of the mapping; a slide with no
    # `layout:` is posted as `default`, so it is on the layout `default` stands for
    view = build.running.call("slides/theme", {"path": "deck.md", "template": TEMPLATE_NAME})[
        "theme"
    ]
    expected = ["Title Only", *(view["aliases"][key] for key in keys[1:])]
    assert [s.slide_layout.name for s in made.slides] == expected
    assert len({s.slide_layout.name for s in made.slides}) > 1


def multi_layout_template(tmp_path, drop=()):
    """A template of python-pptx's own with several layouts, minus the layouts named in `drop`."""
    template = Presentation()
    for name in drop:
        template.slide_layouts.remove(template.slide_layouts.get_by_name(name))
    template.save(tmp_path / "multi.pptx")


def test_each_slide_of_a_template_deck_is_on_the_layout_the_slide_view_shows(build, tmp_path):
    multi_layout_template(tmp_path)
    keys = ["title", "default", "two-cols", "code", "section", "Title Only"]
    slides = [{"layout": key, "items": [text_item("title", "# T")]} for key in keys]
    made = Presentation(
        io.BytesIO(build({"template": "multi.pptx", "slides": slides}, str(tmp_path)))
    )
    (tmp_path / "deck.md").write_text("# T\n")
    view = build.running.call("slides/theme", {"path": "deck.md", "template": "multi.pptx"})[
        "theme"
    ]
    expected = [view["aliases"][key] for key in keys[:-1]] + ["Title Only"]
    assert [s.slide_layout.name for s in made.slides] == expected
    assert len(made.slides) == len(keys) and len(set(expected)) > 1
    last = made.slide_layouts[len(made.slide_layouts) - 1].name
    assert last not in expected  # never the template's last layout by default


def test_a_title_slot_puts_the_title_in_the_named_placeholder_of_the_layout(
    build, tmp_path, google_like_template
):
    # Caption Only has one text placeholder, a body one: no title placeholder to fill by role
    layout_name = "Caption Only"
    oracle = Presentation(str(google_like_template))
    (slot,) = [
        p
        for p in oracle.slide_layouts.get_by_name(layout_name).placeholders
        if p.placeholder_format.type == PP_PLACEHOLDER.BODY
    ]
    slide = {
        "layout": layout_name,
        "title_slot": slot.name,
        "items": [text_item("title", "# Captioned")],
    }
    made, _ = on_generated_template(build, tmp_path, google_like_template, [slide])
    (written,) = made.slides
    (title,) = written.placeholders
    assert title.placeholder_format.idx == slot.placeholder_format.idx
    assert title.placeholder_format.type == PP_PLACEHOLDER.BODY
    assert title.text == "Captioned"
    assert not [s for s in written.shapes if not s.is_placeholder]


def test_a_title_slot_the_layout_does_not_have_is_refused_by_name(build, tmp_path):
    multi_layout_template(tmp_path)
    slides = [
        {"layout": "Blank", "title_slot": "Slide Title", "items": [text_item("title", "# T")]}
    ]
    with pytest.raises(HalfError, match="the layout Blank has no placeholder Slide Title"):
        build({"template": "multi.pptx", "slides": slides}, str(tmp_path))


def test_a_layout_the_template_does_not_have_is_refused_by_name(build, tmp_path):
    multi_layout_template(tmp_path)
    for wanted in ("unknown", ""):
        slides = [{"layout": wanted, "items": [text_item("title", "# T")]}]
        with pytest.raises(HalfError, match=f'no layout "{wanted}"'):
            build({"template": "multi.pptx", "slides": slides}, str(tmp_path))


def test_a_template_without_a_blank_layout_still_gives_every_slide_its_own_layout(build, tmp_path):
    multi_layout_template(tmp_path, drop=("Blank",))
    slides = [{"layout": "default", "items": [text_item("body", "text")]}]
    made = Presentation(
        io.BytesIO(build({"template": "multi.pptx", "slides": slides}, str(tmp_path)))
    )
    (tmp_path / "deck.md").write_text("# T\n")
    view = build.running.call("slides/theme", {"path": "deck.md", "template": "multi.pptx"})[
        "theme"
    ]
    (slide,) = made.slides
    assert slide.slide_layout.name == view["aliases"]["default"] == "Title and Content"
    assert slide.placeholders[1].text == "text"


def test_items_without_a_place_of_their_own_are_written_at_the_stage_rects_the_page_posts(
    build, tmp_path
):
    (tmp_path / "pic.png").write_bytes(png_bytes(40, 30))
    stage = {"x": 2.7, "y": 30.9, "w": 25, "h": 25}
    items = [
        {
            **text_item("left", "text\n\n![](pic.png)"),
            "images": [stage],
            "stage": box(2, 20, 40, 60),
        },
        {**item("cell", None, id="c", code="x = 1"), "stage": box(52, 23.7, 44.3, 40)},
    ]
    slide = {"layout": "default", "items": items}
    made = Presentation(io.BytesIO(build({"slides": [slide]}, str(tmp_path))))
    width, height = made.slide_width, made.slide_height
    (picture,) = [s for s in made.slides[0].shapes if s.shape_type == MSO_SHAPE_TYPE.PICTURE]
    (cell,) = [
        s
        for s in made.slides[0].shapes
        if "x = 1" in (s.text_frame.text if s.has_text_frame else "")
    ]
    for shape, rect in ((picture, stage), (cell, box(52, 23.7, 44.3, 40))):
        got = [shape.left / width, shape.top / height, shape.width / width, shape.height / height]
        want = [rect["x"] / 100, rect["y"] / 100, rect["w"] / 100, rect["h"] / 100]
        assert got == pytest.approx(want, abs=0.001)


def test_a_deck_without_a_template_uses_the_blank_layout_and_free_text(build, tmp_path):
    slides = [
        {
            "layout": "two-cols",
            "items": [
                {**text_item("title", "# Free"), "stage": box(5, 5, 90, 10)},
                {**text_item("left", "x"), "stage": box(5, 20, 40, 60)},
            ],
        }
    ]
    made = Presentation(io.BytesIO(build({"slides": slides}, str(tmp_path))))
    (slide,) = made.slides
    assert slide.slide_layout.name == "Blank"
    assert not list(slide.placeholders)
    assert [s.text_frame.text for s in slide.shapes] == ["Free", "x"]


# ---- the deck's template edits: artwork pictures and text style of the layout's pieces

TINY_TEMPLATE = Path(__file__).parent / "fixtures" / "tiny.pptx"


def named(shapes, name):
    """The shape called `name` of a python-pptx shape collection, or None."""
    return next((s for s in shapes if s.name == name), None)


def test_a_layout_that_moves_the_masters_picture_takes_it_over_and_the_others_keep_it(
    build, tmp_path
):
    # the generated template draws no picture on a layout or master, so the tiny template, whose
    # master draws one, stands in
    shutil.copy(TINY_TEMPLATE, tmp_path / "tiny.pptx")
    moved = {"layout": "Title Only", "items": [], "template": {"pic": [10, 20, 30, 40]}}
    other = {"layout": "Title Slide", "items": []}
    made = Presentation(
        io.BytesIO(build({"template": "tiny.pptx", "slides": [moved, other]}, str(tmp_path)))
    )
    width, height = made.slide_width, made.slide_height
    picture = named(made.slide_layouts.get_by_name("Title Only").shapes, "pic")
    assert picture is not None
    assert (picture.left, picture.top) == (width * 10 // 100, height * 20 // 100)
    assert (picture.width, picture.height) == (width * 30 // 100, height * 40 // 100)
    assert picture.image.blob  # its image came along
    assert named(made.slide_layouts.get_by_name("Title Slide").shapes, "pic") is None
    # the other layout still shows the master's own picture, at the master's place
    master = named(made.slide_master.shapes, "pic")
    assert master is not None
    assert (master.left, master.width) == (10, 300000)
    untouched = named(Presentation(str(TINY_TEMPLATE)).slide_master.shapes, "pic")
    assert untouched is not None
    assert (untouched.left, untouched.width) == (10, 300000)


def test_a_layout_hides_the_masters_picture_and_slides_of_one_layout_that_disagree_are_refused(
    build, tmp_path
):
    shutil.copy(TINY_TEMPLATE, tmp_path / "tiny.pptx")
    hidden = {"layout": "Title Only", "items": [], "template": {"pic": "hidden"}}
    made = Presentation(
        io.BytesIO(build({"template": "tiny.pptx", "slides": [hidden]}, str(tmp_path)))
    )
    assert named(made.slide_layouts.get_by_name("Title Only").shapes, "pic") is None
    assert named(made.slide_master.shapes, "pic") is not None
    other = {"layout": "Title Only", "items": [], "template": {"pic": [1, 2, 3, 4]}}
    with pytest.raises(HalfError, match="pic"):
        build({"template": "tiny.pptx", "slides": [hidden, other]}, str(tmp_path))
