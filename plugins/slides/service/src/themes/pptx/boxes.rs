//! The placeholder boxes of a master or layout: where text goes on a slide, and in what font,
//! size and colour, read through the inheritance chain from the shape to the master's text styles.

use serde_json::{Map, Value, json};
use skyde_service::Error;

use super::paint::{Canvas, color, float, required_num};
use super::xml::Node;
use super::{font_ok, round_to};

/// The theme's major (heading) and minor (body) font names.
pub struct Fonts {
    /// The major font's typeface.
    pub head: String,
    /// The minor font's typeface.
    pub body: String,
}

/// The placeholder role a type names, when it has a fixed one.
fn role_of(kind: &str) -> Option<&'static str> {
    match kind {
        "title" | "ctrTitle" => Some("title"),
        "subTitle" => Some("subtitle"),
        "pic" => Some("pic"),
        "ftr" => Some("footer"),
        "sldNum" => Some("slide_number"),
        "dt" => Some("date"),
        _ => None,
    }
}

/// The master placeholder type a layout placeholder of type `kind` inherits from.
fn base_kind(kind: &str) -> Option<&'static str> {
    match kind {
        "body" | "chart" | "bitmap" | "orgChart" | "media" | "obj" | "pic" | "subTitle" | "tbl" => {
            Some("body")
        }
        "title" | "ctrTitle" => Some("title"),
        "dt" => Some("dt"),
        "ftr" => Some("ftr"),
        "sldNum" => Some("sldNum"),
        _ => None,
    }
}

/// The `ph` element of a shape that is a placeholder.
pub(crate) fn ph_of(shape: &Node) -> Option<&Node> {
    shape.kids.first()?.at("nvPr/ph")
}

/// The type of a placeholder; `obj` when it names none.
fn ph_kind(ph: &Node) -> &str {
    ph.attr("type")
        .filter(|kind| !kind.is_empty())
        .unwrap_or("obj")
}

/// The placeholder shapes among the children of a shape tree.
fn placeholders(tree: &Node) -> impl Iterator<Item = &Node> {
    tree.kids.iter().filter(|shape| ph_of(shape).is_some())
}

/// True when the shape tree holds a content placeholder (type `obj`, the type of one that names
/// none): the place a slide's body, a table or a picture goes.
pub(crate) fn holds_content(tree: &Node) -> bool {
    placeholders(tree).any(|shape| ph_of(shape).is_some_and(|ph| ph_kind(ph) == "obj"))
}

/// The placeholders of a shape tree that have a role, each role once, in tree order: the fixed
/// roles of `role_of`, and `body` and `body2` for the first and second of the others.
pub(crate) fn placeholder_roles(tree: &Node) -> Vec<(&'static str, &Node)> {
    let mut found: Vec<(&'static str, &Node)> = Vec::new();
    let mut body_count = 0;
    for shape in placeholders(tree) {
        let Some(ph) = ph_of(shape) else { continue };
        let role = role_of(ph_kind(ph)).or_else(|| {
            body_count += 1;
            match body_count {
                1 => Some("body"),
                2 => Some("body2"),
                _ => None,
            }
        });
        if let Some(role) = role.filter(|role| found.iter().all(|(seen, _)| seen != role)) {
            found.push((role, shape));
        }
    }
    found
}

/// (left, top, width, height) in EMU written on the shape itself; each `None` when absent.
fn own_frame(shape: &Node) -> Result<[Option<i64>; 4], Error> {
    let xfrm = if shape.name == "graphicFrame" {
        shape.child("xfrm")
    } else {
        shape.at("spPr/xfrm")
    };
    let Some(xfrm) = xfrm else {
        return Ok([None; 4]);
    };
    let pick = |part: &str, a: &str| -> Result<Option<i64>, Error> {
        xfrm.child(part).map(|n| required_num(n, a)).transpose()
    };
    Ok([
        pick("off", "x")?,
        pick("off", "y")?,
        pick("ext", "cx")?,
        pick("ext", "cy")?,
    ])
}

/// What the lookup finds along the inheritance chain.
#[derive(Default)]
struct Style<'a> {
    size: Option<&'a str>,
    bold: Option<&'a str>,
    fill: Option<&'a Node>,
    face: Option<&'a str>,
    align: Option<&'a str>,
    anchor: Option<&'a str>,
}

/// The text style of a placeholder: the first value found along the shape itself, its master
/// placeholder, then the master's text styles of `kind`.
fn style_lookup<'a>(chain: &[&'a Node], master: &'a Node, kind: &str) -> Style<'a> {
    let mut levels: Vec<&Node> = chain
        .iter()
        .filter_map(|shape| shape.at("txBody/lstStyle/lvl1pPr"))
        .collect();
    levels.extend(master.at(&format!("txStyles/{kind}/lvl1pPr")));
    let defaults: Vec<&Node> = levels
        .iter()
        .filter_map(|level| level.child("defRPr"))
        .collect();
    let set = |name: &str| {
        defaults
            .iter()
            .find_map(|d| d.attr(name).filter(|v| !v.is_empty()))
    };
    Style {
        size: set("sz"),
        bold: set("b"),
        fill: defaults.iter().find_map(|d| d.child("solidFill")),
        face: defaults
            .iter()
            .find_map(|d| d.child("latin"))
            .and_then(|l| l.attr("typeface")),
        align: levels
            .iter()
            .find_map(|l| l.attr("algn").filter(|v| !v.is_empty())),
        anchor: chain.iter().find_map(|s| {
            s.at("txBody/bodyPr")?
                .attr("anchor")
                .filter(|v| !v.is_empty())
        }),
    }
}

/// The font a face name stands for: `head` or `body` when it is the theme's own, else the name
/// itself; a name that could not sit safely in CSS is `body`.
fn font_of(face: &str, fonts: &Fonts) -> String {
    let font = if face == "+mj-lt" || face == fonts.head {
        "head"
    } else if face == "+mn-lt" || face == fonts.body {
        "body"
    } else {
        face
    };
    if font_ok(font) { font } else { "body" }.to_owned()
}

/// The placeholder boxes of one shape tree: `{role: {x, y, w, h (percent), font, size, color,
/// align, valign, bold}}`.
///
/// Roles are title, subtitle, body, body2, pic, footer, `slide_number` and date; further body
/// placeholders are ignored. `master` is the master's root (its text styles); `base_tree` is the
/// master's shape tree when `tree` is a layout's, whose placeholders inherit from it.
///
/// # Errors
/// A position, size or colour of a placeholder is malformed.
pub fn boxes(
    canvas: &Canvas,
    tree: &Node,
    master: &Node,
    base_tree: Option<&Node>,
    fonts: &Fonts,
) -> Result<Map<String, Value>, Error> {
    let mut out = Map::new();
    for (role, shape) in placeholder_roles(tree) {
        let style_kind = match role {
            "title" => "titleStyle",
            "body" | "body2" | "subtitle" => "bodyStyle",
            _ => "otherStyle",
        };
        let look = Look {
            canvas,
            master,
            base_tree,
            fonts,
        };
        if let Some(value) = look.placeholder(shape, style_kind)? {
            out.insert(role.to_owned(), value);
        }
    }
    if !out.contains_key("slide_number") {
        out.extend(number_box(canvas, tree, master, fonts)?);
    }
    Ok(out)
}

/// What a placeholder's box is read against: the stage, the master and the inheritance base.
struct Look<'a> {
    canvas: &'a Canvas,
    master: &'a Node,
    base_tree: Option<&'a Node>,
    fonts: &'a Fonts,
}

impl Look<'_> {
    /// The box of the placeholder `shape`, its frame and text style completed from the master
    /// placeholder of its type and the master's text styles `style_kind`; `None` when no frame
    /// results.
    fn placeholder(&self, shape: &Node, style_kind: &str) -> Result<Option<Value>, Error> {
        let ph = ph_of(shape).ok_or_else(|| Error::Internal("a placeholder lost its ph".into()))?;
        let kind = ph_kind(ph);
        let base = self.base_tree.and_then(|base_tree| {
            let wanted = base_kind(kind)?;
            placeholders(base_tree).find(|b| ph_of(b).is_some_and(|p| ph_kind(p) == wanted))
        });
        let mut frame = own_frame(shape)?;
        if let Some(base) = base {
            for (own, inherited) in frame.iter_mut().zip(own_frame(base)?) {
                *own = own.or(inherited);
            }
        }
        let [Some(left), Some(top), Some(width), Some(height)] = frame else {
            return Ok(None);
        };
        let chain: Vec<&Node> = std::iter::once(shape).chain(base).collect();
        let style = style_lookup(&chain, self.master, style_kind);
        let colour = style
            .fill
            .map(|fill| color(self.canvas, fill))
            .transpose()?
            .flatten();
        box_value(
            self.canvas,
            [left, top, width, height],
            &style,
            colour.map(|(hex, _)| hex),
            self.fonts,
        )
        .map(Some)
    }
}

/// The text placeholders of a shape tree, in tree order: those of type title, `ctrTitle`,
/// `subTitle`, body and object (the type of one that names none). The slots a layout offers a
/// title or a body text.
pub(crate) fn text_placeholders(tree: &Node) -> impl Iterator<Item = &Node> {
    placeholders(tree).filter(|shape| {
        ph_of(shape).is_some_and(|ph| {
            matches!(
                ph_kind(ph),
                "title" | "ctrTitle" | "subTitle" | "body" | "obj"
            )
        })
    })
}

/// The name of a shape (its `cNvPr name`), empty when it has none.
pub(crate) fn name_of(shape: &Node) -> &str {
    shape
        .kids
        .first()
        .and_then(|props| props.child("cNvPr"))
        .and_then(|props| props.attr("name"))
        .unwrap_or_default()
}

/// The slots of one shape tree: for each text placeholder (`text_placeholders`), in tree order,
/// `{name, x, y, w, h, font, size, color, align, valign, bold}` as `boxes` gives a box, `name`
/// being the shape's own. A placeholder whose frame is nowhere in the chain has no slot.
///
/// # Errors
/// A position, size or colour of a placeholder is malformed.
pub fn slots(
    canvas: &Canvas,
    tree: &Node,
    master: &Node,
    base_tree: Option<&Node>,
    fonts: &Fonts,
) -> Result<Vec<Value>, Error> {
    let look = Look {
        canvas,
        master,
        base_tree,
        fonts,
    };
    let mut out = Vec::new();
    for shape in text_placeholders(tree) {
        let is_title = ph_of(shape).is_some_and(|ph| matches!(ph_kind(ph), "title" | "ctrTitle"));
        let style_kind = if is_title { "titleStyle" } else { "bodyStyle" };
        if let Some(mut value) = look.placeholder(shape, style_kind)? {
            value["name"] = json!(name_of(shape));
            out.push(value);
        }
    }
    Ok(out)
}

/// A box's JSON: `frame` (left, top, width, height in EMU) in percent of the stage, then the
/// text look `style` names, `colour` being the text's `#RRGGBB` when it has one.
fn box_value(
    canvas: &Canvas,
    frame: [i64; 4],
    style: &Style,
    colour: Option<String>,
    fonts: &Fonts,
) -> Result<Value, Error> {
    let [left, top, width, height] = frame;
    let size = match style.size {
        Some(text) => text.trim().parse::<i64>().map_err(|_| {
            Error::refused(
                format!("a placeholder's size is not a number: {text:?}"),
                400,
            )
        })?,
        None => 1800,
    };
    let percent = |value: i64, whole: i64| round_to(float(value) / float(whole) * 100.0, 2);
    Ok(json!({
        "x": percent(left, canvas.width),
        "y": percent(top, canvas.height),
        "w": percent(width, canvas.width),
        "h": percent(height, canvas.height),
        "font": font_of(style.face.unwrap_or("+mn-lt"), fonts),
        "size": round_to(float(size) / 100.0 * 12700.0 * canvas.scale, 1),
        "color": colour.unwrap_or_else(|| "#000000".to_owned()),
        "align": match style.align { Some("ctr") => "c", Some("r") => "r", _ => "l" },
        "valign": match style.anchor { Some("ctr") => "m", Some("b") => "b", _ => "t" },
        "bold": style.bold == Some("1"),
    }))
}

/// The `slide_number` box of a shape tree whose number is a plain text box instead of a
/// `sldNum` placeholder (templates draw it that way): the first non-placeholder text shape with
/// a `slidenum` field. Its place is the shape's own frame, its alignment the field's paragraph's,
/// its size, colour and face the field's run properties; `None` when the tree has no such shape
/// or the shape has no frame. The slide draws the number into this box, the template's own text
/// is not drawn.
///
/// # Errors
/// A position, size or colour of the shape is malformed.
pub(crate) fn number_box(
    canvas: &Canvas,
    tree: &Node,
    master: &Node,
    fonts: &Fonts,
) -> Result<Option<(String, Value)>, Error> {
    let is_number = |field: &&Node| field.name == "fld" && field.attr("type") == Some("slidenum");
    let Some((shape, paragraph, field)) = tree
        .kids
        .iter()
        .filter(|shape| shape.name == "sp" && ph_of(shape).is_none())
        .flat_map(|shape| {
            shape
                .at("txBody")
                .into_iter()
                .flat_map(move |body| body.children("p").map(move |p| (shape, p)))
        })
        .find_map(|(shape, p)| Some((shape, p, p.kids.iter().find(is_number)?)))
    else {
        return Ok(None);
    };
    let [Some(left), Some(top), Some(width), Some(height)] = own_frame(shape)? else {
        return Ok(None);
    };
    // the field's own run properties win over what the shape's list style and the master give
    let inherited = style_lookup(&[shape], master, "otherStyle");
    let run = field.child("rPr");
    let style = Style {
        size: run
            .and_then(|r| r.attr("sz"))
            .filter(|v| !v.is_empty())
            .or(inherited.size),
        face: run
            .and_then(|r| r.child("latin"))
            .and_then(|l| l.attr("typeface"))
            .or(inherited.face),
        align: paragraph
            .at("pPr")
            .and_then(|p| p.attr("algn"))
            .or(inherited.align),
        ..inherited
    };
    let colour = run
        .and_then(|r| r.child("solidFill"))
        .or(inherited.fill)
        .map(|fill| color(canvas, fill))
        .transpose()?
        .flatten();
    let value = box_value(
        canvas,
        [left, top, width, height],
        &style,
        colour.map(|(hex, _)| hex),
        fonts,
    )?;
    Ok(Some(("slide_number".to_owned(), value)))
}

/// The percent of the text colour a footer strip is drawn in, the rest being the background's.
const FOOTER_SHARE: u32 = 60;
/// A footer's text size (twelve points, in hundredths) and the height of its strip, one and a
/// half lines of it (EMU).
const FOOTER_SIZE: &str = "1200";
const FOOTER_LINE: i64 = 228_600;
/// Where the strip ends when no art reaches the bottom of the slide, in percent of its height.
const FOOTER_FLOOR: i64 = 97;

/// `fg` mixed with `bg` so that `FOOTER_SHARE` percent of the result is `fg`; `fg` itself when
/// either is not a `#RRGGBB`.
fn faded(fg: &str, bg: &str) -> String {
    let channels = |hex: &str| -> Option<[u32; 3]> {
        let digits = hex.strip_prefix('#').filter(|d| d.len() == 6)?;
        let byte = |at: usize| u32::from_str_radix(&digits[at..at + 2], 16).ok();
        Some([byte(0)?, byte(2)?, byte(4)?])
    };
    let (Some(front), Some(back)) = (channels(fg), channels(bg)) else {
        return fg.to_owned();
    };
    let [red, green, blue] =
        [0, 1, 2].map(|at| (front[at] * FOOTER_SHARE + back[at] * (100 - FOOTER_SHARE) + 50) / 100);
    format!("#{red:02X}{green:02X}{blue:02X}")
}

/// The footer box of a layout that has none: a one-line strip just above the lowest band of
/// artwork, left-aligned with the layout's body box (its title box, else the left edge) and as
/// wide, in the text colour `fg` faded towards the background `bg`.
///
/// `art` holds the frames (EMU) of the artwork drawn on the layout. The band is the highest top
/// among the frames that start in the lower half of the slide and reach its bottom 15 percent; a
/// frame that starts higher (a background) is no band. Without a band the strip ends near the
/// bottom edge.
///
/// # Errors
/// As `box_value`.
pub(crate) fn footer_strip(
    canvas: &Canvas,
    art: &[[i64; 4]],
    boxes: &Map<String, Value>,
    (fg, bg): (&str, Option<&str>),
    fonts: &Fonts,
) -> Result<Value, Error> {
    let band_top = art
        .iter()
        .filter(|[_, top, _, height]| {
            *top * 2 >= canvas.height && (top + height) * 20 > canvas.height * 17
        })
        .map(|frame| frame[1])
        .min()
        .unwrap_or(canvas.height * FOOTER_FLOOR / 100);
    let style = Style {
        size: Some(FOOTER_SIZE),
        ..Style::default()
    };
    let mut strip = box_value(
        canvas,
        [0, band_top - FOOTER_LINE, 0, FOOTER_LINE],
        &style,
        Some(faded(fg, bg.unwrap_or(fg))),
        fonts,
    )?;
    let aligned = ["body", "title"].iter().find_map(|role| boxes.get(*role));
    strip["x"] = aligned.map_or(json!(5.0), |own| own["x"].clone());
    strip["w"] = aligned.map_or(json!(60.0), |own| own["w"].clone());
    Ok(strip)
}
