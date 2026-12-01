"""Generate examples/skyline.pptx, the sample deck's own slide template, with python-pptx.

The template is built from python-pptx's blank default and then redrawn: 16:9, an Inter type pair,
a teal-and-navy colour scheme, and five layouts (Title Slide, Title and Content, Two Content,
Title Only, Section Header) with simple geometric artwork. Nothing is taken from another template.

Run from the repository root: `.venv/bin/python examples/make_template.py`.
"""

import pathlib

from lxml import etree
from pptx import Presentation
from pptx.dml.color import RGBColor
from pptx.enum.shapes import MSO_SHAPE
from pptx.opc.constants import RELATIONSHIP_TYPE as RT
from pptx.util import Emu

OUT = pathlib.Path(__file__).with_name("skyline.pptx")
NS = {"a": "http://schemas.openxmlformats.org/drawingml/2006/main"}
SLIDE_W, SLIDE_H = 12192000, 6858000  # 16:9, in EMU

NAVY, INK, PAPER, MIST = "14324A", "1B2433", "FFFFFF", "F4F7F9"
TEAL, AMBER = "0E9AA7", "F2994A"
SCHEME = {  # theme colour slot -> hex
    "dk1": INK, "lt1": PAPER, "dk2": NAVY, "lt2": MIST,
    "accent1": TEAL, "accent2": AMBER, "accent3": "5B7DB1", "accent4": "7BC47F",
    "accent5": "C25B7A", "accent6": "8C7AE6", "hlink": TEAL, "folHlink": "5B7DB1",
}  # fmt: skip
FONT = "Inter"
KEPT_LAYOUTS = ["Title Slide", "Title and Content", "Two Content", "Title Only", "Section Header"]


def percent(x, y, w, h):
    """A box given in percent of the slide as (left, top, width, height) in EMU."""
    return (
        Emu(int(SLIDE_W * x / 100)),
        Emu(int(SLIDE_H * y / 100)),
        Emu(int(SLIDE_W * w / 100)),
        Emu(int(SLIDE_H * h / 100)),
    )


def retheme(master):
    """Write the colour scheme and the font pair into the master's theme part."""
    part = master.part.part_related_by(RT.THEME)
    root = etree.fromstring(part.blob)
    root.find(".//a:clrScheme", NS).set("name", "Skyline")
    for slot, value in SCHEME.items():
        slot_element = root.find(f".//a:clrScheme/a:{slot}", NS)
        for child in list(slot_element):
            slot_element.remove(child)
        etree.SubElement(slot_element, f"{{{NS['a']}}}srgbClr").set("val", value)
    root.find(".//a:fontScheme", NS).set("name", "Skyline")
    for kind in ("majorFont", "minorFont"):
        root.find(f".//a:{kind}/a:latin", NS).set("typeface", FONT)
    part._blob = etree.tostring(root, xml_declaration=True, encoding="UTF-8", standalone=True)


def paint_background(element, hex_colour):
    """Give a master or layout element a solid background colour."""
    c_sld = element.find("{http://schemas.openxmlformats.org/presentationml/2006/main}cSld")
    for old in c_sld.findall("{http://schemas.openxmlformats.org/presentationml/2006/main}bg"):
        c_sld.remove(old)
    xml = (
        '<p:bg xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" '
        'xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><p:bgPr><a:solidFill>'
        f'<a:srgbClr val="{hex_colour}"/></a:solidFill><a:effectLst/></p:bgPr></p:bg>'
    )
    c_sld.insert(0, etree.fromstring(xml))


def style_text(placeholder, size, colour, bold=False, align="l"):
    """Set the level-1 text style of a placeholder: size, colour, weight and alignment.

    It is written into the placeholder's list style, which is what a slide's text inherits.
    """
    body = placeholder._element.txBody
    old = body.find("a:lstStyle", NS)
    style = etree.fromstring(
        f'<a:lstStyle xmlns:a="{NS["a"]}"><a:lvl1pPr algn="{align}"><a:defRPr sz="{size * 100}" '
        f'b="{int(bold)}"><a:solidFill><a:srgbClr val="{colour}"/></a:solidFill></a:defRPr>'
        "</a:lvl1pPr></a:lstStyle>"
    )
    body.replace(old, style)


def place(layout, kind, box, size, colour, bold=False, align="l"):
    """Move and style the layout's placeholders whose name starts with `kind`."""
    found = [p for p in layout.placeholders if p.name.startswith(kind)]
    for shape, one_box in zip(found, box if isinstance(box, list) else [box] * len(found)):
        shape.left, shape.top, shape.width, shape.height = percent(*one_box)
        style_text(shape, size, colour, bold, align)


def artwork(scratch, layout, drawings):
    """Draw shapes on a scratch slide and move them into `layout` (layouts cannot draw them).

    `drawings` is a list of (kind, (x, y, w, h) in percent, colour, transparency in percent).
    The shapes are inserted first so the placeholders stay on top.
    """
    tree = layout.shapes._spTree
    for index, (kind, box, colour, see_through) in enumerate(drawings):
        shape = scratch.shapes.add_shape(kind, *percent(*box))
        shape.fill.solid()
        shape.fill.fore_color.rgb = RGBColor.from_string(colour)
        shape.line.fill.background()
        if see_through:
            solid = shape._element.find(".//a:solidFill/a:srgbClr", NS)
            etree.SubElement(solid, f"{{{NS['a']}}}alpha").set(
                "val", str(100000 - see_through * 1000)
            )
        shape.name = f"Art {index + 1}"
        tree.insert(2 + index, shape._element)


def drop_unused_layouts(master):
    """Remove every layout of the master that is not in KEPT_LAYOUTS."""
    ids = master._element.find(
        "{http://schemas.openxmlformats.org/presentationml/2006/main}sldLayoutIdLst"
    )
    for layout in list(master.slide_layouts):
        if layout.name in KEPT_LAYOUTS:
            continue
        for entry in list(ids):
            if (
                master.part.related_part(
                    entry.get(
                        "{http://schemas.openxmlformats.org/officeDocument/2006/relationships}id"
                    )
                )
                is layout.part
            ):
                master.part.drop_rel(
                    entry.get(
                        "{http://schemas.openxmlformats.org/officeDocument/2006/relationships}id"
                    )
                )
                ids.remove(entry)


def main():
    """Build the template file."""
    prs = Presentation()
    prs.slide_width, prs.slide_height = Emu(SLIDE_W), Emu(SLIDE_H)
    master = prs.slide_master
    retheme(master)
    paint_background(master._element, MIST)
    scratch = prs.slides.add_slide(master.slide_layouts.get_by_name("Blank"))

    # master text boxes: where a layout that does not move them finds them
    for shape in master.placeholders:
        if shape.name.startswith("Title"):
            shape.left, shape.top, shape.width, shape.height = percent(6, 6, 88, 16)
            style_text(shape, 32, NAVY, bold=True)
        elif shape.name.startswith("Text"):
            shape.left, shape.top, shape.width, shape.height = percent(6, 27, 88, 62)
            style_text(shape, 20, INK)
    bar = [(MSO_SHAPE.RECTANGLE, (0, 0, 100, 1.2), TEAL, 0)]
    artwork(scratch, master, bar)

    layouts = {layout.name: layout for layout in master.slide_layouts}
    cover = layouts["Title Slide"]
    paint_background(cover._element, NAVY)
    artwork(
        scratch,
        cover,
        [
            (MSO_SHAPE.HEXAGON, (62, -12, 52, 92), TEAL, 78),
            (MSO_SHAPE.HEXAGON, (78, 38, 34, 62), AMBER, 70),
            (MSO_SHAPE.HEXAGON, (52, 62, 20, 36), "FFFFFF", 90),
        ],
    )
    cover._element.set("showMasterSp", "0")
    place(cover, "Title", (8, 30, 62, 24), 48, PAPER, bold=True)
    place(cover, "Subtitle", (8, 57, 62, 14), 22, "BFD9E6")

    place(layouts["Title and Content"], "Title", (6, 6, 88, 16), 32, NAVY, bold=True)
    place(layouts["Title and Content"], "Content", (6, 27, 88, 62), 20, INK)
    two = layouts["Two Content"]
    place(two, "Title", (6, 6, 88, 16), 32, NAVY, bold=True)
    place(two, "Content", [(6, 27, 42, 62), (52, 27, 42, 62)], 20, INK)
    only = layouts["Title Only"]
    place(only, "Title", (6, 6, 88, 16), 32, NAVY, bold=True)

    section = layouts["Section Header"]
    paint_background(section._element, TEAL)
    section._element.set("showMasterSp", "0")
    artwork(scratch, section, [(MSO_SHAPE.HEXAGON, (70, 10, 44, 80), PAPER, 85)])
    place(section, "Title", (8, 34, 60, 22), 44, PAPER, bold=True)
    place(section, "Text", (8, 58, 60, 12), 20, "E6F6F7")

    for holder in [master, *layouts.values()]:
        tone = "BFD9E6" if holder.name in ("Title Slide", "Section Header") else "6B7A88"
        place(holder, "Footer", (6, 91, 60, 5), 12, tone)
        place(holder, "Slide Number", (88, 91, 6, 5), 12, tone, align="r")
        place(holder, "Date", (70, 91, 15, 5), 12, tone, align="r")

    for shape in list(scratch.shapes):
        shape._element.getparent().remove(shape._element)
    prs.part.drop_rel(prs.slides._sldIdLst[0].rId)
    del prs.slides._sldIdLst[0]
    drop_unused_layouts(master)
    prs.save(OUT)


if __name__ == "__main__":
    main()
