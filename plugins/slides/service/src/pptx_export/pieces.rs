//! The places a deck gives the artwork pictures of its template layouts: a slide's `template`
//! post names a picture by its shape name (spaces as `-`) and gives `[x, y, w, h]` in percent of the
//! slide or `"hidden"`. The exported copy's layout XML is changed; the template file never is. A
//! picture the layout shows from its master cannot be moved there, so a layout that asks for one
//! takes over the master's shapes first (`take_over`); the layouts that ask nothing keep the master.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::ops::Range;

use quick_xml::Reader;
use quick_xml::events::Event;
use serde_json::Value;
use skyde_service::Error;

use super::assemble::{
    Edit, Layout, Master, attribute, ends, next_rel_ids, opens, relative, rewrite, start_is,
};
use super::slide::percent_of;
use crate::themes::pptx::shapes::key_of;
use crate::themes::pptx::xml::{Node, escape};

/// Where a picture goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    /// Where the template draws it.
    Keep,
    /// Not drawn.
    Hidden,
    /// At `[x, y, w, h]` in percent of the slide.
    At([f64; 4]),
}

impl Place {
    /// The place a post's member `value` asks for.
    fn of(key: &str, value: &Value) -> Result<Place, Error> {
        if value.is_null() {
            return Ok(Place::Keep);
        }
        if value == "hidden" {
            return Ok(Place::Hidden);
        }
        let frame: Option<Vec<f64>> = value
            .as_array()
            .map(|items| items.iter().filter_map(Value::as_f64).collect());
        match (frame.as_deref(), value.as_array().map(Vec::len)) {
            (Some(&[x, y, w, h]), Some(4)) => Ok(Place::At([x, y, w, h])),
            _ => Err(Error::refused(
                format!("template member {key}: expected [x, y, w, h] or \"hidden\""),
                400,
            )),
        }
    }
}

/// A picture to change in the layout that draws it.
pub struct Change {
    /// The layout part whose shape tree holds the picture.
    pub part: String,
    /// The picture's member name.
    pub key: String,
    /// Where it goes; never `Keep`.
    pub place: Place,
}

/// What the export does to the template's layouts.
pub struct Plan {
    /// The layouts (part name) that take over their master's shapes, with the master.
    pub takeovers: Vec<(String, Master)>,
    /// The pictures to move or remove, in the layout parts.
    pub changes: Vec<Change>,
}

/// What every slide asks of each picture, checked to agree within a layout.
#[derive(Default)]
pub struct Asked {
    /// By (layout part, picture): the place and the layout's name.
    places: HashMap<(String, String), (Place, String)>,
    /// The layouts that ask for a picture of their master to change, by part name.
    takeovers: HashMap<String, Master>,
}

impl Asked {
    /// Records what `slide`'s `template` post asks of the pictures of its `layout`.
    ///
    /// # Errors
    /// A member is neither a place nor `"hidden"`, or another slide of the same layout asked the
    /// picture elsewhere (the layout draws it once for all its slides).
    pub fn ask(&mut self, layout: &Layout, slide: &Value) -> Result<(), Error> {
        for piece in &layout.pieces {
            let place = Place::of(&piece.key, &slide["template"][&piece.key])?;
            let first = self
                .places
                .entry((layout.part.clone(), piece.key.clone()))
                .or_insert_with(|| (place, layout.name.clone()));
            if first.0 != place {
                return Err(Error::refused(
                    format!(
                        "the picture {} is placed differently by slides of the layout \"{}\": \
                         the layout draws it once for all of them",
                        piece.key, layout.name
                    ),
                    400,
                ));
            }
            if place != Place::Keep && piece.part != layout.part {
                self.takeovers
                    .insert(layout.part.clone(), layout.master.clone());
            }
        }
        Ok(())
    }

    /// What to do to the layouts, in a stable order.
    #[must_use]
    pub fn plan(self) -> Plan {
        let mut changes: Vec<Change> = self
            .places
            .into_iter()
            .filter(|(_, (place, _))| *place != Place::Keep)
            .map(|((part, key), (place, _))| Change { part, key, place })
            .collect();
        changes.sort_by(|a, b| (&a.part, &a.key).cmp(&(&b.part, &b.key)));
        let mut takeovers: Vec<(String, Master)> = self.takeovers.into_iter().collect();
        takeovers.sort_by(|a, b| a.0.cmp(&b.0));
        Plan { takeovers, changes }
    }
}

/// A top-level shape of a shape tree, by its bytes.
struct Shape {
    /// The shape's element: `pic`, `sp`, `cxnSp` or `grpSp`.
    pic: bool,
    /// Its name, spaces written `-`.
    key: String,
    /// Its bytes in the part.
    range: Range<usize>,
    /// It is a placeholder (text a slide fills, not artwork).
    placeholder: bool,
}

/// The top-level shapes of the shape tree in `xml`, and where a new shape goes first (after the
/// tree's own group properties).
fn shapes(xml: &[u8]) -> Result<(Vec<Shape>, usize), Error> {
    let broken = |defect: &dyn std::fmt::Display| {
        Error::refused(format!("cannot read a layout's shapes: {defect}"), 400)
    };
    let position = |reader: &Reader<&[u8]>| usize::try_from(reader.buffer_position()).unwrap_or(0);
    let mut reader = Reader::from_reader(xml);
    let (mut depth, mut tree_depth) = (0usize, None);
    let mut open: Option<(usize, bool, Option<String>, bool)> = None;
    let (mut found, mut first) = (Vec::new(), 0);
    loop {
        let before = position(&reader);
        let event = reader.read_event().map_err(|defect| broken(&defect))?;
        match &event {
            Event::Eof => break,
            Event::Start(tag) | Event::Empty(tag) => {
                let is_start = matches!(event, Event::Start(_));
                let element = ["sp", "cxnSp", "pic", "grpSp"]
                    .into_iter()
                    .find(|kind| start_is(tag, kind));
                if tree_depth.is_none() && is_start && start_is(tag, "spTree") {
                    tree_depth = Some(depth + 1);
                } else if is_start && tree_depth == Some(depth) && element.is_some() {
                    open = Some((before, element == Some("pic"), None, false));
                } else if let Some((_, _, name, placeholder)) = &mut open {
                    if name.is_none() && start_is(tag, "cNvPr") {
                        *name = attribute(tag, "name");
                    }
                    *placeholder |= start_is(tag, "ph");
                }
                depth += usize::from(is_start);
            }
            Event::End(_) => {
                depth = depth.saturating_sub(1);
                if tree_depth == Some(depth) && ends(&event, "grpSpPr") {
                    first = position(&reader);
                }
                if tree_depth == Some(depth)
                    && open.is_some()
                    && !ends(&event, "grpSpPr")
                    && let Some((start, pic, name, placeholder)) = open.take()
                {
                    found.push(Shape {
                        pic,
                        key: key_of(&name.unwrap_or_default()),
                        range: start..position(&reader),
                        placeholder,
                    });
                }
            }
            _ => {}
        }
    }
    Ok((found, first))
}

/// An opening tag as markup with its attributes passed through `change(name, value)`, which
/// returns a new value or none to keep it.
fn retag(
    tag: &quick_xml::events::BytesStart<'_>,
    empty: bool,
    mut change: impl FnMut(&str, &str) -> Option<String>,
) -> String {
    let mut out = format!("<{}", tag.name().into_inner());
    for attribute in tag.attributes().flatten() {
        let name = attribute.key.as_ref();
        let value = attribute
            .normalized_value(quick_xml::XmlVersion::Implicit1_0)
            .map(std::borrow::Cow::into_owned)
            .unwrap_or_default();
        let value = change(name, &value).unwrap_or(value);
        let _ = write!(out, " {name}=\"{}\"", escape(&value));
    }
    out.push_str(if empty { "/>" } else { ">" });
    out
}

/// The layout `layout` (with its relationships `rels`, part name `part`) after it takes over
/// the shapes of `master` that are not placeholders: they are copied into its tree beneath its own
/// shapes in the master's drawing order, with new shape ids and the image relationships they
/// need, and the layout stops showing the master's shapes. Returns the layout and its
/// relationships.
///
/// # Errors
/// A part is malformed.
pub fn take_over(
    layout: &[u8],
    rels: &[u8],
    part: &str,
    master_xml: &[u8],
    master: &Master,
) -> Result<(Vec<u8>, Vec<u8>), Error> {
    let hidden = rewrite(layout, "a layout", |event| match event {
        Event::Start(tag) if start_is(tag, "sldLayout") => {
            let mut open = retag(tag, false, |name, _| {
                (name == "showMasterSp").then(|| "0".to_owned())
            });
            if attribute(tag, "showMasterSp").is_none() {
                open.insert_str(open.len() - 1, " showMasterSp=\"0\"");
            }
            Edit::Instead(open)
        }
        _ => Edit::Keep,
    })?;
    let mut next_id = Node::parse(&hidden, "a layout")?
        .descendants()
        .into_iter()
        .filter(|node| node.name == "cNvPr")
        .filter_map(|node| node.attr("id")?.parse::<u32>().ok())
        .max()
        .unwrap_or(0)
        + 1;
    let mut rel_ids = next_rel_ids(rels)?;
    let mut mapped: HashMap<String, String> = HashMap::new();
    let mut added = String::new();
    let mut copies = Vec::new();
    for shape in shapes(master_xml)?.0.iter().filter(|s| !s.placeholder) {
        let copy = rewrite(
            &master_xml[shape.range.clone()],
            "a master shape",
            |event| {
                let (Event::Start(tag) | Event::Empty(tag)) = event else {
                    return Edit::Keep;
                };
                let empty = matches!(event, Event::Empty(_));
                if start_is(tag, "cNvPr") {
                    let id = next_id;
                    next_id += 1;
                    return Edit::Instead(retag(tag, empty, |name, _| {
                        (name == "id").then(|| id.to_string())
                    }));
                }
                let refers = |name: &str, value: &str| {
                    name.starts_with("r:") && master.rels.iter().any(|rel| rel.id == value)
                };
                if !tag
                    .attributes()
                    .flatten()
                    .any(|a| refers(a.key.as_ref(), &a.value))
                {
                    return Edit::Keep;
                }
                Edit::Instead(retag(tag, empty, |name, value| {
                    if !refers(name, value) {
                        return None;
                    }
                    let new = mapped.entry(value.to_owned()).or_insert_with(|| {
                        let new = format!("rId{}", rel_ids.next().unwrap_or(0));
                        if let Some(rel) = master.rels.iter().find(|rel| rel.id == value) {
                            let _ = write!(
                                added,
                                "<Relationship Id=\"{new}\" Type=\"{}\" Target=\"{}\"/>",
                                rel.kind,
                                relative(part, &rel.target)
                            );
                        }
                        new
                    });
                    Some(new.clone())
                }))
            },
        )?;
        copies.extend(copy);
    }
    let at = shapes(&hidden)?.1;
    let mut xml = hidden[..at].to_vec();
    xml.extend(copies);
    xml.extend_from_slice(&hidden[at..]);
    let text = String::from_utf8_lossy(rels).into_owned();
    let end = text
        .rfind("</Relationships>")
        .ok_or_else(|| Error::refused("a layout's relationships are malformed", 400))?;
    let rels = format!("{}{added}{}", &text[..end], &text[end..]);
    Ok((xml, rels.into_bytes()))
}

/// The XML of the picture `xml` with its frame set to `place` on a slide of `size` EMU.
fn moved(xml: &[u8], place: [f64; 4], size: [i64; 2]) -> Result<Vec<u8>, Error> {
    let [x, y, w, h] = place;
    let [width, height] = size;
    let frame = |tag: &quick_xml::events::BytesStart<'_>, attrs: String| {
        let name = tag.name().into_inner();
        Edit::Replace(format!("<{name} {attrs}/>"))
    };
    rewrite(xml, "a picture", |event| match event {
        // the frame's `off` has x and y; its `ext` has cx and cy (an `ext` of an extension list
        // has a uri)
        Event::Empty(tag) | Event::Start(tag)
            if opens(event, "off") && attribute(tag, "x").is_some() =>
        {
            frame(
                tag,
                format!(
                    "x=\"{}\" y=\"{}\"",
                    percent_of(width, x),
                    percent_of(height, y)
                ),
            )
        }
        Event::Empty(tag) | Event::Start(tag)
            if opens(event, "ext") && attribute(tag, "cx").is_some() =>
        {
            frame(
                tag,
                format!(
                    "cx=\"{}\" cy=\"{}\"",
                    percent_of(width, w),
                    percent_of(height, h)
                ),
            )
        }
        _ => Edit::Keep,
    })
}

/// The layout `xml` with the pictures `changes` names moved or removed.
///
/// # Errors
/// The XML is malformed.
pub fn apply(xml: &[u8], changes: &[&Change], size: [i64; 2]) -> Result<Vec<u8>, Error> {
    let mut out = xml.to_vec();
    // from the last picture back, so the ranges of the earlier ones stay valid
    for Shape { key, range, .. } in shapes(xml)?.0.into_iter().filter(|s| s.pic).rev() {
        let Some(change) = changes.iter().find(|change| change.key == key) else {
            continue;
        };
        let replacement = match change.place {
            Place::At(place) => moved(&xml[range.clone()], place, size)?,
            Place::Hidden | Place::Keep => Vec::new(),
        };
        out.splice(range, replacement);
    }
    Ok(out)
}
