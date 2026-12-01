"""A generated 16:9 template shaped like a Google Slides export, for the tests that read a template.

It stands in for a downloaded template, so that the tests need no file outside the repository. Its
theme swaps the slot colours (dk1 white, lt1 navy), which is what such an export does: text must
follow the colour map and not the slot names.
"""

import lxml.etree as etree
from pptx import Presentation
from pptx.enum.shapes import PP_PLACEHOLDER
from pptx.opc.constants import RELATIONSHIP_TYPE as RT
from pptx.oxml import parse_xml
from pptx.util import Emu

STAGE = (9144000, 5143500)
MASTER_NAME = "google-like"
NAVY = "0E293C"
WHITE = "FFFFFF"
TEAL = "00E1C6"
# the layouts kept from python-pptx's own template, then the one added below
LAYOUT_NAMES = [
    "Title Slide",
    "Title and Content",
    "Section Header",
    "Two Content",
    "Title Only",
    "Blank",
    "Caption Only",
]
A = "http://schemas.openxmlformats.org/drawingml/2006/main"


def _set_slot_colours(theme_part):
    """Give the theme part dk1 white, lt1 navy and a teal accent1, whatever it had."""
    theme = parse_xml(theme_part.blob)
    for slot, value in (("dk1", WHITE), ("lt1", NAVY), ("accent1", TEAL)):
        (element,) = theme.xpath(f"//a:clrScheme/a:{slot}")
        for child in list(element):
            element.remove(child)
        element.append(parse_xml(f'<a:srgbClr xmlns:a="{A}" val="{value}"/>'))
    theme_part._blob = etree.tostring(
        theme, xml_declaration=True, encoding="UTF-8", standalone=True
    )


def _caption_only_layout(prs):
    """Turn the layout `Content with Caption` into one with a single body placeholder."""
    layout = prs.slide_layouts.get_by_name("Content with Caption")
    layout._element.cSld.set("name", "Caption Only")
    for placeholder in list(layout.placeholders):
        if placeholder.placeholder_format.type != PP_PLACEHOLDER.BODY:
            placeholder._element.getparent().remove(placeholder._element)


def build_google_like_template(path):
    """Write the template to `path`: 16:9, seven named layouts, swapped slot colours."""
    prs = Presentation()
    prs.slide_width, prs.slide_height = (Emu(side) for side in STAGE)
    prs.slide_master._element.cSld.set("name", MASTER_NAME)
    _caption_only_layout(prs)
    for layout in list(prs.slide_layouts):
        if layout.name not in LAYOUT_NAMES:
            prs.slide_layouts.remove(layout)
    _set_slot_colours(prs.slide_master.part.part_related_by(RT.THEME))
    prs.save(str(path))
