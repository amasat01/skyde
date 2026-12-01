"""Tests of themes read from a .pptx template, through the half's `slides/theme`.

They cover structure, aliases, shapes, inheritance and hostile input; python-pptx reads the
templates independently of the code under test. The colour transforms, the cache and the size
counts of the importer are Rust tests in the crate (`themes/pptx.rs`, `themes/pptx/paint.rs`).
"""

import os
import re
import shutil
import xml.etree.ElementTree as ET
import zipfile

import lxml.etree as etree
import pytest
from google_like_template import LAYOUT_NAMES, NAVY, TEAL, WHITE
from halfproc import Half, StubHost
from pictures import png_bytes
from pptx import Presentation
from pptx.opc.constants import RELATIONSHIP_TYPE as RT
from pptx.oxml import parse_xml
from pptx.parts.image import Image, ImagePart

NSDECL = (
    'xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" '
    'xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" '
    'xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"'
)
XF = '<a:xfrm><a:off x="{x}" y="{y}"/><a:ext cx="{w}" cy="{h}"/></a:xfrm>'


def sp(i, geom, fill, x=0, y=0, w=914400, h=457200):
    return parse_xml(
        f'<p:sp {NSDECL}><p:nvSpPr><p:cNvPr id="{i}" name="s{i}"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr>'
        f"<p:spPr>{XF.format(x=x, y=y, w=w, h=h)}{geom}{fill}<a:ln><a:noFill/></a:ln></p:spPr></p:s"
        "p>"
    )


def prst(name, av=""):
    return f'<a:prstGeom prst="{name}"><a:avLst>{av}</a:avLst></a:prstGeom>'


def scheme(val, *mods):
    return (
        f'<a:solidFill><a:schemeClr val="{val}">'
        + "".join(f'<a:{k} val="{v}"/>' for k, v in mods)
        + "</a:schemeClr></a:solidFill>"
    )


@pytest.fixture(scope="module")
def tiny(tmp_path_factory):
    """Build a small pptx whose master has a schemeClr+lumMod rect.

    It also has a custGeom triangle, a group with a hexagon, a picture; 'Title Only' adds a
    roundRect and an unsupported star5 and loses its title xfrm; 'Blank' hides the master shapes.
    """
    prs = Presentation()
    m = prs.slide_master
    tree = m._element.find(".//{*}spTree")
    tree.append(sp(90, prst("rect"), scheme("bg1", ("lumMod", 50000))))
    tree.append(
        sp(
            91,
            '<a:custGeom><a:pathLst><a:path w="100" h="100"><a:moveTo><a:pt x="0" '
            'y="100"/></a:moveTo>'
            '<a:lnTo><a:pt x="50" y="0"/></a:lnTo><a:lnTo><a:pt x="100" '
            'y="100"/></a:lnTo><a:close/></a:path>'
            "</a:pathLst></a:custGeom>",
            scheme("accent1"),
        )
    )
    tree.append(
        parse_xml(
            f'<p:grpSp {NSDECL}><p:nvGrpSpPr><p:cNvPr id="92" '
            'name="g"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr>'
            '<a:xfrm><a:off x="1000" y="2000"/><a:ext cx="1000" cy="1000"/><a:chOff x="0" '
            'y="0"/><a:chExt cx="500" cy="500"/></a:xfrm>'
            "</p:grpSpPr></p:grpSp>"
        )
    )
    tree[-1].append(sp(93, prst("hexagon"), scheme("accent2"), 100, 100, 200, 200))
    rid = m.part.relate_to(ImagePart.new(prs.part.package, Image.from_blob(png_bytes())), RT.IMAGE)
    tree.append(
        parse_xml(
            f'<p:pic {NSDECL}><p:nvPicPr><p:cNvPr id="94" '
            'name="pic"/><p:cNvPicPr/><p:nvPr/></p:nvPicPr><p:blipFill>'
            f'<a:blip r:embed="{rid}"/><a:stretch><a:fillRect/></a:stretch></p:blipFill><p:spPr>'
            f"{XF.format(x=10, y=10, w=300000, h=300000)}{prst('rect')}</p:spPr></p:pic>"
        )
    )
    lay = prs.slide_layouts.get_by_name("Title Only")
    assert lay is not None
    lt = lay._element.find(".//{*}spTree")
    lt.append(sp(95, prst("roundRect"), scheme("tx1", ("lumOff", 25000))))
    lt.append(sp(96, prst("star5"), scheme("accent3")))
    title = next(
        s
        for s in lay.placeholders
        if s.placeholder_format.type is not None and "TITLE" in str(s.placeholder_format.type)
    )
    if title._element.spPr.xfrm is not None:
        title._element.spPr.remove(title._element.spPr.xfrm)
    blank = prs.slide_layouts.get_by_name("Blank")
    assert blank is not None
    blank._element.set("showMasterSp", "0")
    path = tmp_path_factory.mktemp("pptx") / "tiny.pptx"
    prs.save(str(path))
    return str(path)


def master_theme(path):
    """Colours/fonts of the slide master's theme part, read straight from the zip."""
    with zipfile.ZipFile(path) as z:
        rels = etree.fromstring(z.read("ppt/slideMasters/_rels/slideMaster1.xml.rels"))
        target = next(r.get("Target") for r in rels if r.get("Type").endswith("/theme"))
        th = etree.fromstring(z.read("ppt/theme/" + os.path.basename(target)))
    a = "{http://schemas.openxmlformats.org/drawingml/2006/main}"
    cols = {}
    for n in (
        "dk1",
        "lt1",
        "dk2",
        "lt2",
        "accent1",
        "accent2",
        "accent3",
        "accent4",
        "accent5",
        "accent6",
        "hlink",
    ):
        c = th.find(f".//{a}clrScheme/{a}{n}")[0]
        cols["--" + n] = (
            "#" + (c.get("val") if c.tag.endswith("srgbClr") else c.get("lastClr")).upper()
        )
    for k, n in (("--font-head", "majorFont"), ("--font-body", "minorFont")):
        cols[k] = th.find(f".//{a}{n}/{a}latin").get("typeface")
    return cols


TOP_PICTURES = "./p:pic[not(./p:nvPicPr/p:nvPr/p:ph)]"


def expected_shapes(path, layout_name):
    """Count the non-placeholder leaf shapes the layout plus (unless hidden) the master draw.

    The count comes from the XML. A top-level picture is not counted: the layout lists it in
    `pictures` for the page to draw, see `expected_pictures`.
    """
    with open(path, "rb") as f:
        prs = Presentation(f)
    lay = prs.slide_layouts.get_by_name(layout_name)
    assert lay is not None
    q = ".//p:sp[not(./p:nvSpPr/p:nvPr/p:ph)] | .//p:pic[not(./p:nvPicPr/p:nvPr/p:ph)] | .//p:cxnSp"
    trees = [lay._element.find(".//{*}spTree")]
    if lay._element.get("showMasterSp") != "0":
        trees.append(prs.slide_master._element.find(".//{*}spTree"))
    return sum(len(tree.xpath(q)) - len(tree.xpath(TOP_PICTURES)) for tree in trees)


def expected_pictures(path, layout_name):
    """The shape names of the top-level pictures the layout shows: its master's, then its own."""
    with open(path, "rb") as f:
        prs = Presentation(f)
    lay = prs.slide_layouts.get_by_name(layout_name)
    assert lay is not None
    trees = []
    if lay._element.get("showMasterSp") != "0":
        trees.append(prs.slide_master._element.find(".//{*}spTree"))
    trees.append(lay._element.find(".//{*}spTree"))
    return [
        pic.xpath("./p:nvPicPr/p:cNvPr/@name")[0].replace(" ", "-")
        for tree in trees
        for pic in tree.xpath(TOP_PICTURES)
    ]


def svg_shape_count(svg):
    return sum(1 for e in ET.fromstring(svg).iter() if "data-s" in e.attrib)


def check_theme(path, th):
    assert th["tokens"] == {
        **master_theme(path),
        "--bg": th["tokens"]["--bg"],
        "--fg": th["tokens"]["--fg"],
    }
    assert re.fullmatch(r"#[0-9A-F]{6}", th["tokens"]["--bg"]) and re.fullmatch(
        r"#[0-9A-F]{6}", th["tokens"]["--fg"]
    )
    assert (
        th["stage"]["w"] == 1920
        and th["source"]["file"] == os.path.basename(path)
        and len(th["source"]["sha256"]) == 64
    )
    ET.fromstring(th["master"]["background"])
    for name, lay in th["layouts"].items():
        assert svg_shape_count(lay["background"]) == expected_shapes(path, name), name
        assert [p["name"] for p in lay["pictures"]] == expected_pictures(path, name), name
        for b in lay["boxes"].values():
            assert set(b) == {
                "x",
                "y",
                "w",
                "h",
                "font",
                "size",
                "color",
                "align",
                "valign",
                "bold",
            }
    for alias, name in th["aliases"].items():
        assert name in th["layouts"], alias
    assert set(th["aliases"]) == {"title", "default", "two-cols", "code", "section"}


@pytest.fixture
def theme_of(tmp_path):
    """`theme_of(path)`: the theme JSON the half's `slides/theme` answers for a template file.

    The template is copied into the half's workspace under its own file name.
    """
    workspace = tmp_path / "ws"
    workspace.mkdir()
    (workspace / "deck.md").write_text("# Hi\n")
    running = Half(StubHost(), workspace=str(workspace), state=tmp_path / "state")

    def ask(path):
        name = os.path.basename(path)
        shutil.copy(path, workspace / name)
        return running.call("slides/theme", {"path": "deck.md", "template": name})

    ask.running, ask.workspace = running, workspace
    yield ask
    running.close()


def loaded(theme_of, path):
    """The theme of `path`, failing the test with the half's own words when it has none."""
    reply = theme_of(path)
    assert "theme_error" not in reply, reply
    return reply["theme"]


def test_a_small_template_loads_with_its_stage_size_and_is_cached(tiny, theme_of):
    th = loaded(theme_of, tiny)
    check_theme(tiny, th)
    assert th["name"] == "tiny" and th["stage"]["h"] == round(1920 * 6858000 / 9144000)
    assert loaded(theme_of, tiny) == th  # the cache itself is a Rust test of the same name


def test_tiny_aliases_resolve_by_type(tiny, theme_of):
    th = loaded(theme_of, tiny)
    for alias, typ in (
        ("title", "title"),
        ("default", "obj"),
        ("two-cols", "twoObj"),
        ("code", "titleOnly"),
        ("section", "secHead"),
    ):
        assert th["layouts"][th["aliases"][alias]]["type"] == typ


def test_a_small_templates_shapes_render_with_their_colour_transforms(tiny, theme_of):
    th = loaded(theme_of, tiny)
    top = th["layouts"]["Title Only"]["background"]
    assert 'fill="#808080"' in th["master"]["background"]  # bg1 (white) lumMod 50% -> 50% grey
    assert 'fill="#404040"' in top and "rx=" in top  # tx1 (black) lumOff 25% -> #404040, roundRect
    assert "<polygon" in top and "<path" in top
    # the master's picture is a piece the page draws from `pictures`, not part of the background
    assert "<image" not in top
    (pic,) = th["layouts"]["Title Only"]["pictures"]
    assert pic["name"] == "pic" and pic["href"].startswith("data:image/png;base64,")
    assert (pic["x"], pic["y"], pic["ratio"]) == (0.0, 0.0, 1.0)
    assert th["layouts"]["Blank"]["pictures"] == []  # showMasterSp="0": none of the master's
    assert "scale(2 2)" in top  # group: ext 1000 / chExt 500
    assert "unsupported prst: star5" in top
    blank = th["layouts"]["Blank"]["background"]  # showMasterSp="0": no master shapes
    assert "data-s" not in blank


def test_tiny_boxes_inherit_master_position(tiny, theme_of):
    th = loaded(theme_of, tiny)
    # 'Title Only' title lost its xfrm: it takes the master title's position
    assert {k: th["layouts"]["Title Only"]["boxes"]["title"][k] for k in "xywh"} == {
        k: th["master"]["boxes"]["title"][k] for k in "xywh"
    }
    assert th["master"]["boxes"]["title"]["size"] > 0


def test_api_deck_theme_and_theme_error(tiny, theme_of):
    workspace = theme_of.workspace
    shutil.copy(tiny, workspace / "t.pptx")
    (workspace / "bad.pptx").write_text("not a pptx")
    ask = theme_of.running.call
    ok = ask("slides/theme", {"path": "deck.md", "template": "t.pptx"})
    assert ok["theme"]["name"] == "t" and "theme_error" not in ok
    none = ask("slides/theme", {"path": "deck.md"})
    assert none.get("theme") is None and "theme_error" not in none
    for template in (
        "nope.pptx",
        "bad.pptx",
    ):  # the deck still loads: the answer carries the failure
        reply = ask("slides/theme", {"path": "deck.md", "template": template})
        assert reply["theme"] is None and reply["theme_error"]
    assert (
        "nope.pptx"
        in ask("slides/theme", {"path": "deck.md", "template": "nope.pptx"})["theme_error"]
    )


def test_a_google_export_like_template_yields_its_name_layouts_and_tokens(
    theme_of, google_like_template
):
    th = loaded(theme_of, str(google_like_template))
    check_theme(str(google_like_template), th)
    assert th["name"] == "google-like" and len(th["layouts"]) == len(LAYOUT_NAMES)
    assert th["tokens"]["--bg"] == f"#{NAVY}" and th["tokens"]["--accent1"] == f"#{TEAL}"
    # Google export swaps the slot colours (dk1 white, lt1 navy): text must follow the clrMap, not
    # slot names
    assert th["tokens"]["--fg"] == f"#{WHITE}" and th["tokens"]["--dk1"] == f"#{WHITE}"
    assert th["layouts"][th["aliases"]["two-cols"]]["type"] == "twoObj"
    assert {"body", "body2"} <= set(th["layouts"][th["aliases"]["two-cols"]]["boxes"])
    # the importer's counts of unsupported prst / fill kinds are read by a Rust test of the crate


def test_hostile_tokens_dropped_and_a_file_over_the_size_cap_refused(tiny, tmp_path, theme_of):
    prs = Presentation(tiny)
    part = prs.slide_master.part.part_related_by(RT.THEME)
    blob = part.blob.replace(b'val="4F81BD"', b'val="red; } body{display:none} /*"')
    assert blob != part.blob
    part._blob = blob.replace(
        b'typeface="Calibri"', b'typeface="x&quot;; } body{display:none} .y{a:&quot;"', 1
    )
    evil = tmp_path / "evil.pptx"
    prs.save(str(evil))
    toks = loaded(theme_of, str(evil))["tokens"]
    assert "--accent1" not in toks and "--font-head" not in toks and "--dk1" in toks
    assert all(
        re.fullmatch(r"#[0-9A-F]{6}", v) for k, v in toks.items() if not k.startswith("--font")
    )
    big = tmp_path / "big.pptx"
    with open(big, "wb") as f:
        f.truncate(50 * 1024**2 + 1)
    reply = theme_of(str(big))
    assert reply["theme"] is None and "larger than" in reply["theme_error"]
