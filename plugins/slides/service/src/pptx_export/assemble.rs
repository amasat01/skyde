//! The package of the written presentation: a template's own parts without its slides (or a
//! skeleton of our own), the new slides and their notes and pictures added, and the lists that
//! tie them together (presentation, relationships, content types) rewritten.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::io::{Cursor, Write as _};

use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, Writer};
use skyde_service::Error;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use super::pieces::{self, Plan};
use crate::themes::pptx::boxes::{name_of, ph_of, placeholder_roles, text_placeholders};
use crate::themes::pptx::package::{Package, Rel, rels_name};
use crate::themes::pptx::shapes::piece_keys;
use crate::themes::pptx::xml::{Node, escape};

const NS: &str = "xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
    xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" \
    xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const CT: &str = "application/vnd.openxmlformats-officedocument";
const EMPTY_TREE: &str = "<p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/>\
    </p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/>\
    <a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"0\" cy=\"0\"/></a:xfrm></p:grpSpPr>";

/// The look of a package written from nothing: the theme fonts and the page's colours.
pub struct Look {
    /// The heading font.
    pub head: String,
    /// The body font.
    pub body: String,
    /// The text colour `RRGGBB`.
    pub fg: String,
    /// The slide background `RRGGBB`.
    pub bg: String,
}

/// A text placeholder of a layout that a box of the slide can fill.
#[derive(Clone, Debug)]
pub struct Holder {
    /// What the placeholder is for: `title`, `subtitle`, `body` or `body2` (the theme's roles);
    /// none for a text placeholder beyond those, which only a slide naming it by `name` fills.
    pub role: Option<&'static str>,
    /// The placeholder's shape name, the one the theme JSON lists as a slot.
    pub name: String,
    /// The placeholder's `type` attribute in the layout; none when it names none.
    pub kind: Option<String>,
    /// The placeholder's `idx` attribute in the layout.
    pub idx: Option<String>,
}

impl Holder {
    /// What tells the placeholder from the others of its layout: its `type` and `idx`.
    #[must_use]
    pub fn id(&self) -> (Option<String>, Option<String>) {
        (self.kind.clone(), self.idx.clone())
    }
}

/// A picture of a layout's artwork the page can place: its member name and the part that draws it
/// (the layout, or its master when the layout shows the master's shapes).
#[derive(Clone, Debug)]
pub struct Piece {
    /// The picture's shape name, spaces written `-`.
    pub key: String,
    /// The name of the part whose shape tree holds the picture.
    pub part: String,
}

/// The master a layout is drawn over: its part and the relationships its shapes refer to.
#[derive(Clone, Debug, Default)]
pub struct Master {
    /// The master's part name.
    pub part: String,
    /// Its relationships to other parts (the images its shapes draw).
    pub rels: Vec<Rel>,
}

/// A slide layout of the template.
#[derive(Debug)]
pub struct Layout {
    /// The layout's name, the key the theme JSON lists it under.
    pub name: String,
    /// The layout's part name.
    pub part: String,
    /// Its text placeholders, in the layout's order.
    pub holders: Vec<Holder>,
    /// The master the layout is drawn over.
    pub master: Master,
    /// Its artwork pictures the page can place: the master's when the layout shows them, then its
    /// own, in drawing order.
    pub pieces: Vec<Piece>,
}

/// The package of a presentation without slides, its parts and where its pieces are.
pub struct Base {
    parts: Vec<(String, Vec<u8>)>,
    presentation: String,
    layouts: Vec<Layout>,
    /// Slide width in EMU.
    pub width: i64,
    /// Slide height in EMU.
    pub height: i64,
    notes_master: Option<String>,
    content_types: Vec<u8>,
}

/// A slide to add: its XML, the media its pictures use and its notes.
pub struct NewSlide {
    /// The part name of the layout it uses.
    pub layout: String,
    /// The `p:sld` document.
    pub xml: String,
    /// The media of its pictures, as indexes into the media list, in the order of their
    /// relationship ids (`rId2`, `rId3`...).
    pub media: Vec<usize>,
    /// The paragraphs of its notes; none when it has none.
    pub notes: Option<Vec<String>>,
}

fn part(name: &str, xml: impl Into<String>) -> (String, Vec<u8>) {
    let xml: String = xml.into();
    let head = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
    (name.to_owned(), format!("{head}{xml}").into_bytes())
}

fn relationships(items: &[(&str, &str, &str)]) -> String {
    let body = items
        .iter()
        .map(|(id, kind, target)| {
            format!("<Relationship Id=\"{id}\" Type=\"{REL}/{kind}\" Target=\"{target}\"/>")
        })
        .collect::<Vec<String>>()
        .concat();
    format!(
        "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{body}</Relationships>"
    )
}

fn theme_xml(look: &Look) -> String {
    let fill = "<a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill>".repeat(3);
    let line =
        "<a:ln w=\"9525\"><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill></a:ln>".repeat(3);
    let effect = "<a:effectStyle><a:effectLst/></a:effectStyle>".repeat(3);
    let font = |tag: &str, face: &str| {
        format!(
            "<a:{tag}><a:latin typeface=\"{}\"/><a:ea typeface=\"\"/><a:cs typeface=\"\"/></a:{tag}>",
            escape(face)
        )
    };
    let accents = ["4F81BD", "C0504D", "9BBB59", "8064A2", "4BACC6", "F79646"];
    let accents = accents
        .iter()
        .enumerate()
        .map(|(n, hex)| {
            format!(
                "<a:accent{0}><a:srgbClr val=\"{hex}\"/></a:accent{0}>",
                n + 1
            )
        })
        .collect::<Vec<String>>()
        .concat();
    format!(
        "<a:theme xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" name=\"Slides\">\
         <a:themeElements><a:clrScheme name=\"Slides\"><a:dk1><a:srgbClr val=\"{}\"/></a:dk1>\
         <a:lt1><a:srgbClr val=\"{}\"/></a:lt1><a:dk2><a:srgbClr val=\"1F497D\"/></a:dk2>\
         <a:lt2><a:srgbClr val=\"EEECE1\"/></a:lt2>{accents}<a:hlink><a:srgbClr val=\"0000FF\"/>\
         </a:hlink><a:folHlink><a:srgbClr val=\"800080\"/></a:folHlink></a:clrScheme>\
         <a:fontScheme name=\"Slides\">{}{}</a:fontScheme><a:fmtScheme name=\"Slides\">\
         <a:fillStyleLst>{fill}</a:fillStyleLst><a:lnStyleLst>{line}</a:lnStyleLst>\
         <a:effectStyleLst>{effect}</a:effectStyleLst><a:bgFillStyleLst>{fill}</a:bgFillStyleLst>\
         </a:fmtScheme></a:themeElements></a:theme>",
        look.fg,
        look.bg,
        font("majorFont", &look.head),
        font("minorFont", &look.body)
    )
}

/// A presentation of our own without slides: 16:9, one master and one blank layout, the theme
/// fonts and the page's colours. The width is `Inches(13.333)`, the size the export has always
/// had.
#[must_use]
pub fn skeleton(look: &Look) -> Vec<(String, Vec<u8>)> {
    let map = "bg1=\"lt1\" tx1=\"dk1\" bg2=\"lt2\" tx2=\"dk2\" accent1=\"accent1\" accent2=\"accent2\" \
               accent3=\"accent3\" accent4=\"accent4\" accent5=\"accent5\" accent6=\"accent6\" \
               hlink=\"hlink\" folHlink=\"folHlink\"";
    vec![
        part(
            "[Content_Types].xml",
            format!(
                "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
             <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
             <Default Extension=\"xml\" ContentType=\"application/xml\"/>\
             <Override PartName=\"/ppt/presentation.xml\" ContentType=\"{CT}.presentationml.presentation.main+xml\"/>\
             <Override PartName=\"/ppt/slideMasters/slideMaster1.xml\" ContentType=\"{CT}.presentationml.slideMaster+xml\"/>\
             <Override PartName=\"/ppt/slideLayouts/slideLayout1.xml\" ContentType=\"{CT}.presentationml.slideLayout+xml\"/>\
             <Override PartName=\"/ppt/theme/theme1.xml\" ContentType=\"{CT}.theme+xml\"/></Types>"
            ),
        ),
        part(
            "_rels/.rels",
            relationships(&[("rId1", "officeDocument", "ppt/presentation.xml")]),
        ),
        part(
            "ppt/presentation.xml",
            format!(
                "<p:presentation {NS}><p:sldMasterIdLst><p:sldMasterId id=\"2147483648\" r:id=\"rId1\"/></p:sldMasterIdLst>\
             <p:sldSz cx=\"12191695\" cy=\"6858000\"/><p:notesSz cx=\"6858000\" cy=\"9144000\"/></p:presentation>"
            ),
        ),
        part(
            "ppt/_rels/presentation.xml.rels",
            relationships(&[("rId1", "slideMaster", "slideMasters/slideMaster1.xml")]),
        ),
        part(
            "ppt/slideMasters/slideMaster1.xml",
            format!(
                "<p:sldMaster {NS}><p:cSld><p:bg><p:bgPr><a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill>\
             <a:effectLst/></p:bgPr></p:bg><p:spTree>{EMPTY_TREE}</p:spTree></p:cSld><p:clrMap {map}/>\
             <p:sldLayoutIdLst><p:sldLayoutId id=\"2147483649\" r:id=\"rId1\"/></p:sldLayoutIdLst>\
             <p:txStyles><p:titleStyle><a:lvl1pPr><a:defRPr sz=\"4400\"/></a:lvl1pPr></p:titleStyle>\
             <p:bodyStyle><a:lvl1pPr><a:defRPr sz=\"1800\"/></a:lvl1pPr></p:bodyStyle>\
             <p:otherStyle><a:lvl1pPr><a:defRPr sz=\"1800\"/></a:lvl1pPr></p:otherStyle></p:txStyles></p:sldMaster>",
                look.bg
            ),
        ),
        part(
            "ppt/slideMasters/_rels/slideMaster1.xml.rels",
            relationships(&[
                ("rId1", "slideLayout", "../slideLayouts/slideLayout1.xml"),
                ("rId2", "theme", "../theme/theme1.xml"),
            ]),
        ),
        part(
            "ppt/slideLayouts/slideLayout1.xml",
            format!(
                "<p:sldLayout {NS} type=\"blank\" preserve=\"1\"><p:cSld name=\"Blank\"><p:spTree>{EMPTY_TREE}\
             </p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>"
            ),
        ),
        part(
            "ppt/slideLayouts/_rels/slideLayout1.xml.rels",
            relationships(&[("rId1", "slideMaster", "../slideMasters/slideMaster1.xml")]),
        ),
        part("ppt/theme/theme1.xml", theme_xml(look)),
    ]
}

/// The relative path to reach `target` from the part `from`.
pub(super) fn relative(from: &str, target: &str) -> String {
    let source: Vec<&str> = from.split('/').collect();
    let dest: Vec<&str> = target.split('/').collect();
    let common = source[..source.len() - 1]
        .iter()
        .zip(&dest)
        .take_while(|(a, b)| a == b)
        .count();
    let ups = source.len() - 1 - common;
    let mut path = "../".repeat(ups);
    path.push_str(&dest[common..].join("/"));
    path
}

/// The pictures of the shape tree of `part` the page can place.
fn pieces_of(tree: &Node, part: &str) -> Result<Vec<Piece>, Error> {
    Ok(piece_keys(tree)?
        .into_iter()
        .map(|key| Piece {
            key,
            part: part.to_owned(),
        })
        .collect())
}

impl Base {
    /// The base of the presentation `bytes`: its parts that are reachable without its slides, the
    /// layout a new slide uses (the one named Blank, else the last layout) and the slide size.
    ///
    /// # Errors
    /// The bytes are not a presentation, or it has no master, layout or slide size.
    pub fn open(bytes: Vec<u8>) -> Result<Base, Error> {
        let mut package = Package::open(bytes)?;
        let refuse = |what: &str| Error::refused(format!("the template {what}"), 400);
        let presentation = package
            .rels("")?
            .into_iter()
            .find(|rel| rel.is("officeDocument"))
            .ok_or_else(|| refuse("is not a presentation"))?
            .target;
        let root = package.xml(&presentation)?;
        let size = root
            .child("sldSz")
            .ok_or_else(|| refuse("declares no slide size"))?;
        let number = |name: &str| {
            size.attr(name)
                .and_then(|v| v.parse::<i64>().ok())
                .ok_or_else(|| refuse("declares no slide size"))
        };
        let (width, height) = (number("cx")?, number("cy")?);
        let rels = package.rels(&presentation)?;
        // the layouts of every master, in the presentation's order of its masters
        let masters: Vec<String> = root
            .at("sldMasterIdLst")
            .map(|list| {
                list.children("sldMasterId")
                    .filter_map(|m| m.attr("r:id"))
                    .filter_map(|id| rels.iter().find(|rel| rel.id == id))
                    .map(|rel| rel.target.clone())
                    .collect()
            })
            .unwrap_or_default();
        if masters.is_empty() {
            return Err(refuse("has no slide master"));
        }
        let mut layouts = Vec::new();
        for master in &masters {
            layouts.extend(Self::read_layouts(&mut package, master)?);
        }
        if layouts.is_empty() {
            return Err(refuse("has no slide layout"));
        }
        let notes_master = rels
            .iter()
            .find(|rel| rel.is("notesMaster"))
            .map(|rel| rel.target.clone());
        let parts = Self::reachable(&mut package, &presentation)?;
        let content_types = package.read("[Content_Types].xml")?;
        Ok(Base {
            parts,
            presentation,
            layouts,
            width,
            height,
            notes_master,
            content_types,
        })
    }

    /// The layouts of `master`, in its order, each with the placeholders text can fill.
    fn read_layouts(package: &mut Package, master: &str) -> Result<Vec<Layout>, Error> {
        let rels = package.rels(master)?;
        let ids: Vec<String> = package
            .xml(master)?
            .at("sldLayoutIdLst")
            .map(|list| {
                list.children("sldLayoutId")
                    .filter_map(|l| l.attr("r:id"))
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let master_part = Master {
            part: master.to_owned(),
            rels: rels.clone(),
        };
        let master_pieces: Vec<Piece> = match package.xml(master)?.at("cSld/spTree") {
            Some(tree) => pieces_of(tree, master)?,
            None => Vec::new(),
        };
        let mut layouts = Vec::new();
        for id in &ids {
            let Some(rel) = rels.iter().find(|rel| &rel.id == id) else {
                continue;
            };
            let xml = package.xml(&rel.target)?;
            let shows_master = xml.attr("showMasterSp") != Some("0");
            let mut pieces = if shows_master {
                master_pieces.clone()
            } else {
                Vec::new()
            };
            if let Some(tree) = xml.at("cSld/spTree") {
                pieces.extend(pieces_of(tree, &rel.target)?);
            }
            let tree = xml.at("cSld/spTree");
            let roles = tree.map(placeholder_roles).unwrap_or_default();
            let holders = tree
                .into_iter()
                .flat_map(text_placeholders)
                .filter_map(|shape| {
                    let ph = ph_of(shape)?;
                    Some(Holder {
                        role: roles
                            .iter()
                            .find(|(_, owner)| std::ptr::eq(*owner, shape))
                            .map(|(role, _)| *role),
                        name: name_of(shape).to_owned(),
                        kind: ph.attr("type").map(str::to_owned),
                        idx: ph.attr("idx").map(str::to_owned),
                    })
                })
                .collect();
            layouts.push(Layout {
                name: xml
                    .at("cSld")
                    .and_then(|c| c.attr("name"))
                    .unwrap_or_default()
                    .to_owned(),
                part: rel.target.clone(),
                holders,
                master: master_part.clone(),
                pieces,
            });
        }
        Ok(layouts)
    }

    /// The layout called `name`; the last of that name when several share it, as the theme JSON
    /// keeps the last.
    #[must_use]
    pub fn layout_named(&self, name: &str) -> Option<&Layout> {
        self.layouts.iter().rfind(|layout| layout.name == name)
    }

    /// Applies the deck's places for the artwork pictures: each layout that asks for a master's
    /// picture to be moved or hidden first takes over the master's shapes, then the pictures
    /// `plan` names are moved or removed in the layout that draws them.
    ///
    /// # Errors
    /// A part is malformed.
    pub fn place_pieces(&mut self, plan: &Plan) -> Result<(), Error> {
        let size = [self.width, self.height];
        let find = |parts: &[(String, Vec<u8>)], name: &str| {
            parts
                .iter()
                .position(|(part, _)| part == name)
                .ok_or_else(|| Error::Internal(format!("the part {name} vanished")))
        };
        for (layout, master) in &plan.takeovers {
            let (at, rels_at) = (
                find(&self.parts, layout)?,
                find(&self.parts, &rels_name(layout))?,
            );
            let master_xml = self.parts[find(&self.parts, &master.part)?].1.clone();
            let (xml, rels) = pieces::take_over(
                &self.parts[at].1,
                &self.parts[rels_at].1,
                layout,
                &master_xml,
                master,
            )?;
            self.parts[at].1 = xml;
            self.parts[rels_at].1 = rels;
        }
        for (name, bytes) in &mut self.parts {
            let own: Vec<_> = plan.changes.iter().filter(|c| &c.part == name).collect();
            if !own.is_empty() {
                *bytes = pieces::apply(bytes, &own, size)?;
            }
        }
        Ok(())
    }

    /// Every part reachable from the package root without following a relationship to a slide,
    /// with the relationships parts that lead there, in the package's own order.
    fn reachable(
        package: &mut Package,
        presentation: &str,
    ) -> Result<Vec<(String, Vec<u8>)>, Error> {
        let mut seen: HashSet<String> = HashSet::new();
        let mut order: Vec<String> = vec![String::new()];
        let mut next = 0;
        while next < order.len() {
            let source = order[next].clone();
            next += 1;
            for rel in package.rels(&source)? {
                let drops = source == presentation && rel.is("slide");
                if !drops && seen.insert(rel.target.clone()) {
                    order.push(rel.target);
                }
            }
        }
        let mut parts = Vec::new();
        for name in order {
            let rels = rels_name(&name);
            if !name.is_empty() {
                parts.push((
                    name.clone(),
                    package.read(&name).map_err(|_| {
                        Error::refused(format!("the template lacks the part {name}"), 400)
                    })?,
                ));
            }
            if let Ok(bytes) = package.read(&rels) {
                parts.push((rels, bytes));
            }
        }
        Ok(parts)
    }

    /// The names of the parts held.
    fn names(&self) -> HashSet<&str> {
        self.parts.iter().map(|(name, _)| name.as_str()).collect()
    }
}

/// What a rewrite does with one event of an XML part.
pub(super) enum Edit {
    /// Write it unchanged.
    Keep,
    /// Leave it out, with everything it holds when it opens an element.
    Skip,
    /// Write this markup first, then the event.
    Before(String),
    /// Write this markup instead of the event (and of everything it holds).
    Replace(String),
    /// Write this markup instead of the event alone; what an opening tag holds stays.
    Instead(String),
    /// Write the event, then this markup.
    After(String),
}

/// `bytes` with every event passed through `decide`.
pub(super) fn rewrite(
    bytes: &[u8],
    what: &str,
    mut decide: impl FnMut(&Event<'_>) -> Edit,
) -> Result<Vec<u8>, Error> {
    let broken = |defect: &dyn std::fmt::Display| {
        Error::refused(format!("cannot rewrite {what}: {defect}"), 400)
    };
    let mut reader = Reader::from_reader(bytes);
    let mut writer = Writer::new(Vec::new());
    let mut skipping = 0usize;
    loop {
        let event = reader.read_event().map_err(|defect| broken(&defect))?;
        if matches!(event, Event::Eof) {
            break;
        }
        if skipping > 0 {
            match event {
                Event::Start(_) => skipping += 1,
                Event::End(_) => skipping -= 1,
                _ => {}
            }
            continue;
        }
        match decide(&event) {
            Edit::Skip => skipping = usize::from(matches!(event, Event::Start(_))),
            Edit::Instead(markup) => writer.get_mut().extend_from_slice(markup.as_bytes()),
            Edit::Replace(markup) => {
                writer.get_mut().extend_from_slice(markup.as_bytes());
                skipping = usize::from(matches!(event, Event::Start(_)));
            }
            Edit::Keep => writer
                .write_event(event)
                .map_err(|defect| broken(&defect))?,
            Edit::Before(markup) => {
                writer.get_mut().extend_from_slice(markup.as_bytes());
                writer
                    .write_event(event)
                    .map_err(|defect| broken(&defect))?;
            }
            Edit::After(markup) => {
                writer
                    .write_event(event)
                    .map_err(|defect| broken(&defect))?;
                writer.get_mut().extend_from_slice(markup.as_bytes());
            }
        }
    }
    Ok(writer.into_inner())
}

/// True when `event` opens (or is) the element `name` of any prefix.
pub(super) fn opens(event: &Event<'_>, name: &str) -> bool {
    match event {
        Event::Start(tag) | Event::Empty(tag) => start_is(tag, name),
        _ => false,
    }
}

pub(super) fn start_is(tag: &BytesStart<'_>, name: &str) -> bool {
    tag.local_name().as_ref() == name
}

pub(super) fn ends(event: &Event<'_>, name: &str) -> bool {
    matches!(event, Event::End(tag) if tag.local_name().as_ref() == name)
}

/// The value of attribute `name` of an opening tag, if it has one.
pub(super) fn attribute(tag: &BytesStart<'_>, name: &str) -> Option<String> {
    tag.attributes()
        .flatten()
        .find(|a| a.key.as_ref() == name)
        .and_then(|a| {
            a.normalized_value(quick_xml::XmlVersion::Implicit1_0)
                .ok()
                .map(std::borrow::Cow::into_owned)
        })
}

/// A part name not yet in `taken`, made of `prefix`, a number and `suffix`; it is added to `taken`.
fn free_name(taken: &mut HashSet<String>, prefix: &str, suffix: &str) -> String {
    let name = (1..=u32::MAX)
        .map(|n| format!("{prefix}{n}{suffix}"))
        .find(|name| !taken.contains(name))
        .unwrap_or_default();
    taken.insert(name.clone());
    name
}

/// Adds one part and the content type it needs to the lists being built.
struct Output {
    parts: Vec<(String, Vec<u8>)>,
    taken: HashSet<String>,
    overrides: Vec<(String, &'static str)>,
}

impl Output {
    fn add(&mut self, name: &str, bytes: Vec<u8>, content_type: Option<&'static str>) {
        self.taken.insert(name.to_owned());
        self.parts.push((name.to_owned(), bytes));
        if let Some(kind) = content_type {
            self.overrides.push((name.to_owned(), kind));
        }
    }
}

fn notes_master_xml() -> String {
    let map = "bg1=\"lt1\" tx1=\"dk1\" bg2=\"lt2\" tx2=\"dk2\" accent1=\"accent1\" accent2=\"accent2\" \
               accent3=\"accent3\" accent4=\"accent4\" accent5=\"accent5\" accent6=\"accent6\" \
               hlink=\"hlink\" folHlink=\"folHlink\"";
    format!(
        "<p:notesMaster {NS}><p:cSld><p:bg><p:bgRef idx=\"1001\"><a:schemeClr val=\"bg1\"/></p:bgRef></p:bg>\
         <p:spTree>{EMPTY_TREE}<p:sp><p:nvSpPr><p:cNvPr id=\"2\" name=\"Slide Image Placeholder 1\"/>\
         <p:cNvSpPr><a:spLocks noGrp=\"1\" noRot=\"1\" noChangeAspect=\"1\"/></p:cNvSpPr><p:nvPr>\
         <p:ph type=\"sldImg\" idx=\"2\"/></p:nvPr></p:nvSpPr><p:spPr><a:xfrm><a:off x=\"685800\" y=\"1143000\"/>\
         <a:ext cx=\"5486400\" cy=\"3086100\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom>\
         <a:noFill/><a:ln w=\"12700\"><a:solidFill><a:prstClr val=\"black\"/></a:solidFill></a:ln></p:spPr></p:sp>\
         <p:sp><p:nvSpPr><p:cNvPr id=\"3\" name=\"Notes Placeholder 2\"/><p:cNvSpPr><a:spLocks noGrp=\"1\"/>\
         </p:cNvSpPr><p:nvPr><p:ph type=\"body\" sz=\"quarter\" idx=\"3\"/></p:nvPr></p:nvSpPr><p:spPr>\
         <a:xfrm><a:off x=\"685800\" y=\"4400550\"/><a:ext cx=\"5486400\" cy=\"3600450\"/></a:xfrm>\
         <a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr><p:txBody><a:bodyPr/><a:lstStyle/>\
         <a:p><a:pPr lvl=\"0\"/><a:r><a:rPr lang=\"en-US\"/><a:t>Click to edit Master text styles</a:t></a:r></a:p>\
         </p:txBody></p:sp></p:spTree></p:cSld><p:clrMap {map}/><p:notesStyle><a:lvl1pPr marL=\"0\" algn=\"l\" \
         defTabSz=\"914400\" rtl=\"0\" eaLnBrk=\"1\" latinLnBrk=\"0\" hangingPunct=\"1\"><a:defRPr sz=\"1200\" kern=\"1200\">\
         <a:solidFill><a:schemeClr val=\"tx1\"/></a:solidFill><a:latin typeface=\"+mn-lt\"/><a:ea typeface=\"+mn-ea\"/>\
         <a:cs typeface=\"+mn-cs\"/></a:defRPr></a:lvl1pPr></p:notesStyle></p:notesMaster>"
    )
}

fn notes_slide_xml(paragraphs: &[String]) -> String {
    let body: String = paragraphs
        .iter()
        .map(|line| {
            if line.is_empty() {
                "<a:p/>".to_owned()
            } else {
                format!(
                    "<a:p><a:r><a:rPr lang=\"en-US\" dirty=\"0\"/><a:t>{}</a:t></a:r></a:p>",
                    escape(line)
                )
            }
        })
        .collect();
    format!(
        "<p:notes {NS}><p:cSld><p:spTree>{EMPTY_TREE}<p:sp><p:nvSpPr><p:cNvPr id=\"2\" name=\"Slide Image Placeholder 1\"/>\
         <p:cNvSpPr><a:spLocks noGrp=\"1\" noRot=\"1\" noChangeAspect=\"1\"/></p:cNvSpPr><p:nvPr><p:ph type=\"sldImg\"/>\
         </p:nvPr></p:nvSpPr><p:spPr/></p:sp><p:sp><p:nvSpPr><p:cNvPr id=\"3\" name=\"Notes Placeholder 2\"/><p:cNvSpPr>\
         <a:spLocks noGrp=\"1\"/></p:cNvSpPr><p:nvPr><p:ph type=\"body\" idx=\"1\"/></p:nvPr></p:nvSpPr><p:spPr/>\
         <p:txBody><a:bodyPr/><a:lstStyle/>{body}</p:txBody></p:sp></p:spTree></p:cSld><p:clrMapOvr>\
         <a:masterClrMapping/></p:clrMapOvr></p:notes>"
    )
}

/// True when the notes master `xml` has a body placeholder, where the notes text goes.
fn has_notes_body(xml: &[u8]) -> bool {
    Node::parse(xml, "the notes master").is_ok_and(|root| {
        root.descendants()
            .iter()
            .any(|n| n.name == "ph" && n.attr("type") == Some("body"))
    })
}

fn sniff(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("jpeg")
    } else if bytes.starts_with(b"GIF8") {
        Some("gif")
    } else {
        None
    }
}

/// The extension of the image `bytes` (png, jpeg or gif).
///
/// # Errors
/// The bytes are none of the three.
pub fn image_extension(bytes: &[u8]) -> Result<&'static str, Error> {
    sniff(bytes).ok_or_else(|| Error::refused("a picture is not a PNG, JPEG or GIF image", 400))
}

/// The numbers after `rId` in the ids of a relationships part, as the next free id counts from.
pub(super) fn next_rel_ids(rels_xml: &[u8]) -> Result<std::ops::RangeFrom<u32>, Error> {
    let root = Node::parse(rels_xml, "the presentation's relationships")?;
    let highest = root
        .children("Relationship")
        .filter_map(|rel| rel.attr("Id")?.strip_prefix("rId")?.parse::<u32>().ok())
        .max()
        .unwrap_or(0);
    Ok(highest + 1..)
}

impl Base {
    /// The package with `slides` added after the template's own slides were left out.
    ///
    /// `media` are the pictures (extension, bytes) the slides refer to by index.
    ///
    /// # Errors
    /// The template cannot take the notes (its notes master has no text placeholder) or a part
    /// of it is malformed.
    pub fn finish(
        mut self,
        slides: &[NewSlide],
        media: &[(&'static str, Vec<u8>)],
    ) -> Result<Vec<u8>, Error> {
        let take = |parts: &mut Vec<(String, Vec<u8>)>, name: &str| {
            parts
                .iter()
                .position(|(n, _)| n == name)
                .map(|at| parts.remove(at).1)
        };
        let presentation = take(&mut self.parts, &self.presentation)
            .ok_or_else(|| Error::Internal("the presentation part vanished".into()))?;
        let pres_rels_name = rels_name(&self.presentation);
        let pres_rels = take(&mut self.parts, &pres_rels_name)
            .unwrap_or_else(|| relationships(&[]).into_bytes());
        let mut ids = next_rel_ids(&pres_rels)?;
        let taken = self.names().into_iter().map(str::to_owned).collect();
        let mut out = Output {
            parts: std::mem::take(&mut self.parts),
            taken,
            overrides: Vec::new(),
        };
        let mut new_rels: Vec<(String, &str, String)> = Vec::new();
        let notes_master = self.notes_master_for(slides, &mut out, &mut ids, &mut new_rels)?;
        let media_names: Vec<String> = media
            .iter()
            .map(|(ext, bytes)| {
                let name = free_name(&mut out.taken, "ppt/media/image", &format!(".{ext}"));
                out.add(&name, bytes.clone(), None);
                name
            })
            .collect();
        let mut slide_ids = String::new();
        for (index, slide) in slides.iter().enumerate() {
            let name = free_name(&mut out.taken, "ppt/slides/slide", ".xml");
            let notes = match (&slide.notes, &notes_master) {
                (Some(lines), Some(master)) => {
                    Some(Self::add_notes(&mut out, &name, master, lines))
                }
                _ => None,
            };
            Self::add_slide(&mut out, &name, slide, &media_names, notes.as_deref());
            let id = ids.next().unwrap_or(0);
            let _ = write!(
                slide_ids,
                "<p:sldId id=\"{}\" xmlns:r=\"{REL}\" r:id=\"rId{id}\"/>",
                256 + index
            );
            new_rels.push((
                format!("rId{id}"),
                "slide",
                relative(&self.presentation, &name),
            ));
        }
        let presentation =
            Self::edit_presentation(&presentation, &slide_ids, &new_rels, notes_master.is_some())?;
        let pres_rels = Self::edit_rels(&pres_rels, &new_rels)?;
        out.add(
            &self.presentation,
            presentation,
            Some("presentationml.presentation.main+xml"),
        );
        out.parts.push((pres_rels_name, pres_rels));
        let types = self.edit_types(&out)?;
        let mut parts = vec![("[Content_Types].xml".to_owned(), types)];
        parts.extend(out.parts);
        zip_parts(&parts)
    }

    /// The notes master the notes go on: the template's own, or ours added now (with a theme and
    /// the relationship that ties it to the presentation); none when no slide has notes.
    fn notes_master_for(
        &self,
        slides: &[NewSlide],
        out: &mut Output,
        ids: &mut std::ops::RangeFrom<u32>,
        new_rels: &mut Vec<(String, &'static str, String)>,
    ) -> Result<Option<String>, Error> {
        if slides.iter().all(|slide| slide.notes.is_none()) {
            return Ok(None);
        }
        if let Some(name) = &self.notes_master {
            let bytes = out
                .parts
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, b)| b.as_slice());
            if !bytes.is_some_and(has_notes_body) {
                return Err(Error::refused(
                    "the template's notes page has no text placeholder for the notes",
                    400,
                ));
            }
            return Ok(Some(name.clone()));
        }
        let theme = out
            .parts
            .iter()
            .find(|(name, _)| name.starts_with("ppt/theme/"))
            .map(|(_, bytes)| bytes.clone())
            .ok_or_else(|| Error::refused("the template has no theme for the notes", 400))?;
        let theme_name = free_name(&mut out.taken, "ppt/theme/theme", ".xml");
        let master = free_name(&mut out.taken, "ppt/notesMasters/notesMaster", ".xml");
        out.add(&theme_name, theme, Some("theme+xml"));
        let rels = relationships(&[("rId1", "theme", &relative(&master, &theme_name))]);
        out.add(
            &master,
            part(&master, notes_master_xml()).1,
            Some("presentationml.notesMaster+xml"),
        );
        out.parts.push((rels_name(&master), rels.into_bytes()));
        new_rels.push((
            format!("rId{}", ids.next().unwrap_or(0)),
            "notesMaster",
            relative(&self.presentation, &master),
        ));
        Ok(Some(master))
    }

    /// Adds the notes slide of the slide part `slide` and returns its name.
    fn add_notes(out: &mut Output, slide: &str, master: &str, lines: &[String]) -> String {
        let name = free_name(&mut out.taken, "ppt/notesSlides/notesSlide", ".xml");
        out.add(
            &name,
            part(&name, notes_slide_xml(lines)).1,
            Some("presentationml.notesSlide+xml"),
        );
        let rels = relationships(&[
            ("rId1", "notesMaster", &relative(&name, master)),
            ("rId2", "slide", &relative(&name, slide)),
        ]);
        out.parts.push((rels_name(&name), rels.into_bytes()));
        name
    }

    /// Adds the slide part `name`, its relationships (layout, pictures, notes) and its content type.
    fn add_slide(
        out: &mut Output,
        name: &str,
        slide: &NewSlide,
        media: &[String],
        notes: Option<&str>,
    ) {
        let layout = relative(name, &slide.layout);
        let targets: Vec<String> = slide
            .media
            .iter()
            .map(|&m| relative(name, &media[m]))
            .collect();
        let ids: Vec<String> = (2..2 + targets.len()).map(|n| format!("rId{n}")).collect();
        let mut items: Vec<(&str, &str, &str)> = vec![("rId1", "slideLayout", &layout)];
        items.extend(
            ids.iter()
                .zip(&targets)
                .map(|(id, target)| (id.as_str(), "image", target.as_str())),
        );
        let notes_target = notes.map(|n| relative(name, n));
        let notes_id = format!("rId{}", 2 + targets.len());
        if let Some(target) = &notes_target {
            items.push((&notes_id, "notesSlide", target));
        }
        out.add(
            name,
            part(name, slide.xml.clone()).1,
            Some("presentationml.slide+xml"),
        );
        out.parts
            .push((rels_name(name), relationships(&items).into_bytes()));
    }

    /// The presentation with the template's slides and sections left out, `slide_ids` listed and,
    /// when notes were added, the notes master listed.
    fn edit_presentation(
        xml: &[u8],
        slide_ids: &str,
        new_rels: &[(String, &str, String)],
        notes: bool,
    ) -> Result<Vec<u8>, Error> {
        let notes_id = new_rels
            .iter()
            .find(|(_, kind, _)| *kind == "notesMaster")
            .map(|(id, ..)| id.clone());
        let has_notes_list = Node::parse(xml, "the presentation")?
            .child("notesMasterIdLst")
            .is_some();
        let list = format!(
            "<p:sldIdLst xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\">{slide_ids}</p:sldIdLst>"
        );
        let notes_list = notes_id.filter(|_| notes && !has_notes_list).map(|id| {
            format!(
                "<p:notesMasterIdLst xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\">\
                 <p:notesMasterId xmlns:r=\"{REL}\" r:id=\"{id}\"/></p:notesMasterIdLst>"
            )
        });
        rewrite(xml, "the presentation", |event| {
            if opens(event, "sldIdLst") || opens(event, "sectionLst") {
                Edit::Skip
            } else if opens(event, "sldSz") {
                Edit::Before(list.clone())
            } else if ends(event, "sldMasterIdLst") {
                notes_list.clone().map_or(Edit::Keep, Edit::After)
            } else {
                Edit::Keep
            }
        })
    }

    /// The presentation's relationships without those to slides, with `new_rels` added.
    fn edit_rels(xml: &[u8], new_rels: &[(String, &str, String)]) -> Result<Vec<u8>, Error> {
        let added = new_rels
            .iter()
            .map(|(id, kind, target)| {
                format!("<Relationship Id=\"{id}\" Type=\"{REL}/{kind}\" Target=\"{target}\"/>")
            })
            .collect::<Vec<String>>()
            .concat();
        rewrite(xml, "the presentation's relationships", |event| {
            let slide = matches!(event, Event::Empty(tag) | Event::Start(tag)
                if start_is(tag, "Relationship") && attribute(tag, "Type").is_some_and(|t| t.ends_with("/slide")));
            if slide {
                Edit::Skip
            } else if ends(event, "Relationships") {
                Edit::Before(added.clone())
            } else {
                Edit::Keep
            }
        })
    }

    /// The content types listing exactly the parts written, with a default for each picture kind.
    fn edit_types(&self, out: &Output) -> Result<Vec<u8>, Error> {
        let written: HashSet<String> = out
            .parts
            .iter()
            .map(|(name, _)| format!("/{name}"))
            .collect();
        let known = Node::parse(&self.content_types, "[Content_Types].xml")?;
        let defaults: HashSet<&str> = known
            .children("Default")
            .filter_map(|d| d.attr("Extension"))
            .collect();
        let overridden: HashSet<&str> = out
            .overrides
            .iter()
            .map(|(name, _)| name.as_str())
            .collect();
        let mut added = String::new();
        for (ext, kind) in [
            ("png", "image/png"),
            ("jpeg", "image/jpeg"),
            ("gif", "image/gif"),
        ] {
            if !defaults.contains(ext)
                && out
                    .parts
                    .iter()
                    .any(|(name, _)| name.ends_with(&format!(".{ext}")))
            {
                let _ = write!(
                    added,
                    "<Default Extension=\"{ext}\" ContentType=\"{kind}\"/>"
                );
            }
        }
        for (name, kind) in &out.overrides {
            let _ = write!(
                added,
                "<Override PartName=\"/{name}\" ContentType=\"{CT}.{kind}\"/>"
            );
        }
        rewrite(&self.content_types, "[Content_Types].xml", |event| {
            let stale = matches!(event, Event::Empty(tag) | Event::Start(tag)
            if start_is(tag, "Override")
                && attribute(tag, "PartName").is_some_and(|p| {
                    !written.contains(&p) || overridden.contains(p.trim_start_matches('/'))
                }));
            if stale {
                Edit::Skip
            } else if ends(event, "Types") {
                Edit::Before(added.clone())
            } else {
                Edit::Keep
            }
        })
    }
}

/// The parts as a zip, in order.
///
/// # Errors
/// The zip cannot be written.
pub fn zip_parts(parts: &[(String, Vec<u8>)]) -> Result<Vec<u8>, Error> {
    let broken = |defect: &dyn std::fmt::Display| {
        Error::Internal(format!("cannot write the package: {defect}"))
    };
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let mut seen = HashSet::new();
    for (name, bytes) in parts {
        if !seen.insert(name.as_str()) {
            continue;
        }
        zip.start_file(name.as_str(), SimpleFileOptions::default())
            .map_err(|d| broken(&d))?;
        zip.write_all(bytes).map_err(|d| broken(&d))?;
    }
    Ok(zip.finish().map_err(|d| broken(&d))?.into_inner())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap is the test's failure")]

    use super::*;
    use crate::pptx_export::slide::{Media, Style, build_slide};
    use crate::themes::pptx::tests::fixtures::{SLIDE_TITLE, corp_with_slide_title, two_masters};
    use serde_json::json;
    use std::path::Path;

    #[test]
    fn a_template_with_two_masters_offers_the_layouts_of_both() {
        let base = Base::open(two_masters()).unwrap();
        let second = base.layout_named("Dark Title Only").unwrap();
        assert_eq!(second.part, "ppt/slideLayouts/slideLayout12.xml");
        assert!(
            second
                .holders
                .iter()
                .any(|holder| holder.role == Some("title"))
        );
        assert!(base.layout_named("Title Only").is_some());
        // a layout is found by name, whichever master holds it
        assert_eq!(
            base.layout_named("Blank").map(|l| l.name.as_str()),
            Some("Blank")
        );
    }

    #[test]
    fn a_title_slot_names_a_body_typed_placeholder_of_the_templates_own_layout() {
        let base = Base::open(corp_with_slide_title()).unwrap();
        let layout = base.layout_named("Title Only").unwrap();
        let names: Vec<&str> = layout.holders.iter().map(|h| h.name.as_str()).collect();
        assert_eq!(names, ["Title 1", SLIDE_TITLE.0]);
        let slide = json!({"title_slot": SLIDE_TITLE.0, "items": [
            {"type": "md", "role": "title", "text": "# Head",
             "stage": {"x": 10, "y": 20, "w": 50, "h": 5}},
        ]});
        let built = build_slide(
            &slide,
            &Style::of(&json!({})),
            Path::new("."),
            &json!({}),
            &mut Media::default(),
            [1000, 2000],
            layout,
        )
        .unwrap();
        assert!(
            built.xml.contains("<p:ph type=\"body\" idx=\"18\"/>"),
            "{}",
            built.xml
        );
        assert!(!built.xml.contains("txBox"), "{}", built.xml);
    }
}
