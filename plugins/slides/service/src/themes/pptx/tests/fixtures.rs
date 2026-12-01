//! Test templates built from the small fixture presentation: the fixture itself, a copy with
//! changed or added parts, and a copy with a second slide master.
#![allow(clippy::unwrap_used, reason = "a failed unwrap is the test's failure")]

use std::io::{Cursor, Read, Write};

/// A small template made with python-pptx (`tiny` of `test_theme_pptx.py`): a master with a
/// scheme-colour rectangle, a custom triangle, a group with a hexagon and a picture; "Title
/// Only" adds a rounded rectangle and an unsupported star and loses its title position;
/// "Blank" hides the master's shapes.
pub(crate) const TINY: &[u8] = include_bytes!("../../../../../tests/fixtures/tiny.pptx");
/// `TINY` with every part passed through `change(name, bytes)` and the parts `added` after.
pub(crate) fn repacked(
    change: impl Fn(&str, Vec<u8>) -> Vec<u8>,
    added: Vec<(String, Vec<u8>)>,
) -> Vec<u8> {
    let mut source = zip::ZipArchive::new(Cursor::new(TINY)).unwrap();
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for index in 0..source.len() {
        let mut entry = source.by_index(index).unwrap();
        let name = entry.name().to_owned();
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).unwrap();
        out.start_file(name.as_str(), zip::write::SimpleFileOptions::default())
            .unwrap();
        out.write_all(&change(&name, bytes)).unwrap();
    }
    for (name, bytes) in added {
        out.start_file(name.as_str(), zip::write::SimpleFileOptions::default())
            .unwrap();
        out.write_all(&bytes).unwrap();
    }
    out.finish().unwrap().into_inner()
}

/// The text of `TINY`'s part `name`.
fn tiny_part(name: &str) -> String {
    let mut source = zip::ZipArchive::new(Cursor::new(TINY)).unwrap();
    let mut text = String::new();
    source
        .by_name(name)
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    text
}

/// `TINY` with a second master after its own: a solid `#102030` background, a colour map
/// that writes text in `lt1`, and one layout, "Dark Title Only", a copy of "Title Only".
pub(crate) fn two_masters() -> Vec<u8> {
    let master = tiny_part("ppt/slideMasters/slideMaster1.xml");
    let list_start = master.find("<p:sldLayoutIdLst>").unwrap();
    let list_end = master.find("</p:sldLayoutIdLst>").unwrap() + "</p:sldLayoutIdLst>".len();
    let master = format!(
        "{}<p:sldLayoutIdLst><p:sldLayoutId id=\"2147483661\" r:id=\"rId1\"/>\
         </p:sldLayoutIdLst>{}",
        &master[..list_start],
        &master[list_end..]
    )
    .replace(
        "<p:bg><p:bgRef idx=\"1001\"><a:schemeClr val=\"bg1\"/></p:bgRef></p:bg>",
        "<p:bg><p:bgPr><a:solidFill><a:srgbClr val=\"102030\"/></a:solidFill>\
         <a:effectLst/></p:bgPr></p:bg>",
    )
    .replace("bg1=\"lt1\" tx1=\"dk1\"", "bg1=\"dk1\" tx1=\"lt1\"");
    let rel = |id: &str, kind: &str, target: &str| {
        format!(
            "<Relationship Id=\"{id}\" Type=\"http://schemas.openxmlformats.org/\
             officeDocument/2006/relationships/{kind}\" Target=\"{target}\"/>"
        )
    };
    let rels = |inner: String| {
        format!(
            "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/\
             relationships\">{inner}</Relationships>"
        )
        .into_bytes()
    };
    let master_rels = rels(
        [
            rel("rId1", "slideLayout", "../slideLayouts/slideLayout12.xml"),
            rel("rId12", "theme", "../theme/theme1.xml"),
            rel("rId13", "image", "../media/image1.png"),
        ]
        .concat(),
    );
    let layout = tiny_part("ppt/slideLayouts/slideLayout6.xml")
        .replace("name=\"Title Only\"", "name=\"Dark Title Only\"");
    let layout_rels = rels(rel(
        "rId1",
        "slideMaster",
        "../slideMasters/slideMaster2.xml",
    ));
    repacked(
        |name, bytes| match name {
            "ppt/presentation.xml" => String::from_utf8(bytes)
                .unwrap()
                .replace(
                    "</p:sldMasterIdLst>",
                    "<p:sldMasterId id=\"2147483660\" r:id=\"rId99\"/></p:sldMasterIdLst>",
                )
                .into_bytes(),
            "ppt/_rels/presentation.xml.rels" => String::from_utf8(bytes)
                .unwrap()
                .replace(
                    "</Relationships>",
                    &format!(
                        "{}</Relationships>",
                        rel("rId99", "slideMaster", "slideMasters/slideMaster2.xml")
                    ),
                )
                .into_bytes(),
            _ => bytes,
        },
        vec![
            (
                "ppt/slideMasters/slideMaster2.xml".into(),
                master.into_bytes(),
            ),
            (
                "ppt/slideMasters/_rels/slideMaster2.xml.rels".into(),
                master_rels,
            ),
            (
                "ppt/slideLayouts/slideLayout12.xml".into(),
                layout.into_bytes(),
            ),
            (
                "ppt/slideLayouts/_rels/slideLayout12.xml.rels".into(),
                layout_rels,
            ),
        ],
    )
}

/// The page number as a plain text box on the master, as a template draws it: a right-aligned
/// field with its own 12 pt run properties in the colour `bg1`.
const NUMBER_BOX: &str = "<p:sp><p:nvSpPr><p:cNvPr id=\"10\" name=\"Page Number\"/>\
    <p:cNvSpPr txBox=\"1\"/><p:nvPr userDrawn=\"1\"/></p:nvSpPr><p:spPr><a:xfrm>\
    <a:off x=\"11744979\" y=\"6448012\"/><a:ext cx=\"350417\" cy=\"276999\"/></a:xfrm>\
    <a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom><a:noFill/></p:spPr><p:txBody><a:bodyPr/>\
    <a:lstStyle/><a:p><a:pPr algn=\"r\"/><a:fld id=\"{FDAC5C42-9B53-4063-AF51-A40D4C64F718}\" \
    type=\"slidenum\"><a:rPr lang=\"en-GB\" sz=\"1200\"><a:solidFill><a:schemeClr val=\"bg1\"/>\
    </a:solidFill><a:latin typeface=\"Arial\"/></a:rPr><a:t>1</a:t></a:fld></a:p></p:txBody>\
    </p:sp>";

/// The top (EMU) of the band `corp_shaped` draws along the bottom of its master.
pub(crate) const BAND_TOP: i64 = 6_400_000;

/// `xml` without the shapes (`p:sp`) that hold `marker`.
fn without_shapes(xml: &str, marker: &str) -> String {
    let mut rest = xml.to_owned();
    while let Some(at) = rest.find(marker) {
        let start = rest[..at].rfind("<p:sp>").unwrap();
        let end = at + rest[at..].find("</p:sp>").unwrap() + "</p:sp>".len();
        rest.replace_range(start..end, "");
    }
    rest
}

/// `TINY` shaped like a branded 16:9 template: the page number is a text box on the master
/// instead of a placeholder, no master or layout has a footer or a date, the master's picture is
/// cropped 22.388 % at the top and the bottom, a band runs along the bottom edge from `BAND_TOP`,
/// and the colour `bg1` is `#E8E8E3`.
pub(crate) fn corp_shaped() -> Vec<u8> {
    corp_shaped_with("")
}

/// The part of the layout "Title Only" in `TINY`.
const TITLE_ONLY_PART: &str = "ppt/slideLayouts/slideLayout6.xml";

/// The title a branded template draws as a body-typed placeholder: its name, its place on the
/// 12192000 x 6858000 slide (EMU) and its `idx`.
pub(crate) const SLIDE_TITLE: (&str, [i64; 4], u32) =
    ("Slide Title", [500_000, 1_500_000, 3_000_000, 600_000], 18);

/// `corp_shaped` whose layout "Title Only" also has `SLIDE_TITLE` as a body-typed placeholder.
pub(crate) fn corp_with_slide_title() -> Vec<u8> {
    let (name, [x, y, w, h], idx) = SLIDE_TITLE;
    corp_shaped_with(&format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"20\" name=\"{name}\"/><p:cNvSpPr><a:spLocks \
         noGrp=\"1\"/></p:cNvSpPr><p:nvPr><p:ph type=\"body\" idx=\"{idx}\"/></p:nvPr>\
         </p:nvSpPr><p:spPr><a:xfrm><a:off x=\"{x}\" y=\"{y}\"/><a:ext cx=\"{w}\" cy=\"{h}\"/>\
         </a:xfrm></p:spPr><p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:endParaRPr lang=\"en-GB\"/>\
         </a:p></p:txBody></p:sp>"
    ))
}

/// The picture `corp_with_layout_picture` adds to the layout "Title Only": its name (with a space)
/// and its place on the 12192000 x 6858000 slide (EMU).
pub(crate) const LAYOUT_PICTURE: (&str, [i64; 4]) =
    ("Layout Logo", [609_600, 342_900, 1_219_200, 685_800]);

/// `corp_shaped` whose layout "Title Only" also draws `LAYOUT_PICTURE` (the image of the master).
pub(crate) fn corp_with_layout_picture() -> Vec<u8> {
    let (name, [x, y, w, h]) = LAYOUT_PICTURE;
    corp_shaped_with(&format!(
        "<p:pic><p:nvPicPr><p:cNvPr id=\"21\" name=\"{name}\"/><p:cNvPicPr/><p:nvPr/>\
         </p:nvPicPr><p:blipFill><a:blip r:embed=\"rId9\"/><a:stretch><a:fillRect/></a:stretch>\
         </p:blipFill><p:spPr><a:xfrm><a:off x=\"{x}\" y=\"{y}\"/><a:ext cx=\"{w}\" cy=\"{h}\"/>\
         </a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr></p:pic>"
    ))
}

/// `corp_shaped` with the shape `extra` added at the end of the layout "Title Only".
fn corp_shaped_with(extra: &str) -> Vec<u8> {
    repacked(
        |name, bytes| {
            let xml = String::from_utf8_lossy(&bytes).into_owned();
            match name {
                "ppt/presentation.xml" => xml
                    .replace(
                        "cx=\"9144000\" cy=\"6858000\"",
                        "cx=\"12192000\" cy=\"6858000\"",
                    )
                    .into_bytes(),
                "ppt/theme/theme1.xml" => xml
                    .replace(
                        "<a:lt1><a:sysClr val=\"window\" lastClr=\"FFFFFF\"/></a:lt1>",
                        "<a:lt1><a:srgbClr val=\"E8E8E3\"/></a:lt1>",
                    )
                    .into_bytes(),
                "ppt/slideMasters/slideMaster1.xml" => {
                    let band = format!(
                        "<p:sp><p:nvSpPr><p:cNvPr id=\"11\" name=\"Band\"/><p:cNvSpPr/><p:nvPr/>\
                         </p:nvSpPr><p:spPr><a:xfrm><a:off x=\"0\" y=\"{BAND_TOP}\"/>\
                         <a:ext cx=\"12192000\" cy=\"458000\"/></a:xfrm><a:prstGeom prst=\"rect\">\
                         <a:avLst/></a:prstGeom><a:solidFill><a:schemeClr val=\"accent1\"/>\
                         </a:solidFill></p:spPr></p:sp>"
                    );
                    let xml =
                        without_shapes(&without_shapes(&xml, "type=\"sldNum\""), "type=\"ftr\"");
                    without_shapes(&xml, "type=\"dt\"")
                        .replace(
                            "<a:blip r:embed=\"rId13\"/>",
                            "<a:blip r:embed=\"rId13\"/><a:srcRect t=\"22388\" b=\"22388\"/>",
                        )
                        .replace("</p:spTree>", &format!("{NUMBER_BOX}{band}</p:spTree>"))
                        .into_bytes()
                }
                // the relationship a picture added to that layout names
                "ppt/slideLayouts/_rels/slideLayout6.xml.rels" => xml
                    .replace(
                        "</Relationships>",
                        "<Relationship Id=\"rId9\" Type=\"http://schemas.openxmlformats.org/\
                         officeDocument/2006/relationships/image\" \
                         Target=\"../media/image1.png\"/></Relationships>",
                    )
                    .into_bytes(),
                _ if name.starts_with("ppt/slideLayouts/slideLayout") && name.ends_with(".xml") => {
                    let xml =
                        without_shapes(&without_shapes(&xml, "type=\"sldNum\""), "type=\"ftr\"");
                    let xml = without_shapes(&xml, "type=\"dt\"");
                    if name == TITLE_ONLY_PART {
                        xml.replace("</p:spTree>", &format!("{extra}</p:spTree>"))
                    } else {
                        xml
                    }
                    .into_bytes()
                }
                _ => bytes,
            }
        },
        vec![],
    )
}
