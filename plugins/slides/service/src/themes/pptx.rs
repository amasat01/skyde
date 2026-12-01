//! The theme of a `.pptx` file: its masters, layouts,
//! colours and fonts as the shared theme JSON. Parse only: nothing in the file is executed, and
//! only values of the allowed shapes reach the tokens.

pub(crate) mod boxes;
pub(crate) mod package;
mod paint;
pub(crate) mod shapes;
pub(crate) mod xml;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::SystemTime;

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use skyde_service::Error;

use self::boxes::{Fonts, boxes, footer_strip, holds_content, number_box, slots};
use self::package::Package;
use self::paint::{Canvas, compact, decimal, fill, first_color, float, paint, required_num};
use self::shapes::Picture;
use self::xml::Node;
use super::{STAGE_W, hex_color};

/// The most bytes of a template file that is read.
const MAX_BYTES: u64 = 50 * 1024 * 1024;

/// The theme colour slots, in the order the tokens list them (the last, `folHlink`, has no token).
const SCHEME: [&str; 12] = [
    "dk1", "lt1", "dk2", "lt2", "accent1", "accent2", "accent3", "accent4", "accent5", "accent6",
    "hlink", "folHlink",
];

/// Layout `type` values that are named by what they hold, not by the file's word.
const LAYOUT_TYPES: [(&str, &str); 4] = [
    ("tx", "obj"),
    ("objTx", "obj"),
    ("twoColTx", "twoObj"),
    ("twoObjAndObj", "twoObj"),
];

/// The latest template read: its path and modification time, and its theme.
type Cache = Mutex<Option<((PathBuf, SystemTime), Value)>>;

/// The cache `load_theme` keeps.
static CACHE: Cache = Mutex::new(None);

/// True when `value` is a font name safe to put in CSS: 1 to 64 word characters, spaces, dots,
/// pluses and hyphens.
#[must_use]
pub fn font_ok(value: &str) -> bool {
    (1..=64).contains(&value.chars().count())
        && value
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | ' ' | '.' | '+' | '-'))
}

/// True when `value` is `#` and six upper-case hexadecimal digits.
#[must_use]
pub fn hex_ok(value: &str) -> bool {
    value.strip_prefix('#').is_some_and(|hex| {
        hex.len() == 6
            && hex
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'A'..=b'F').contains(&b))
    })
}

/// `value` rounded to `digits` decimals, ties to even on the exact binary value.
#[must_use]
pub fn round_to(value: f64, digits: usize) -> f64 {
    format!("{value:.digits$}").parse().unwrap_or(value)
}

/// What the master's theme part says: the twelve colours and the two font names.
struct ThemeParts {
    scheme: HashMap<String, String>,
    fonts: Fonts,
}

fn theme_parts(theme: &Node) -> Result<ThemeParts, Error> {
    let mut scheme = HashMap::new();
    for name in SCHEME {
        let slot = theme.descendant("clrScheme").and_then(|s| s.child(name));
        let hex = match slot {
            None => "000000".to_owned(),
            Some(slot) => {
                let colour = slot.kids.first().ok_or_else(|| {
                    Error::refused(format!("the theme colour {name} holds no colour"), 400)
                })?;
                let key = if colour.name == "srgbClr" {
                    "val"
                } else {
                    "lastClr"
                };
                colour.attr(key).map(str::to_owned).ok_or_else(|| {
                    Error::refused(format!("the theme colour {name} has no value"), 400)
                })?
            }
        };
        scheme.insert(name.to_owned(), hex);
    }
    let font = |which: &str| -> Result<String, Error> {
        theme
            .descendant("fontScheme")
            .and_then(|f| f.child(which)?.child("latin")?.attr("typeface"))
            .map(str::to_owned)
            .ok_or_else(|| Error::refused(format!("the theme has no {which} latin typeface"), 400))
    };
    Ok(ThemeParts {
        scheme,
        fonts: Fonts {
            head: font("majorFont")?,
            body: font("minorFont")?,
        },
    })
}

/// The background of a `cSld`: (SVG fill attributes, `#RRGGBB` of its first colour), or `None`.
fn background(canvas: &mut Canvas, csld: &Node) -> Result<Option<(String, Option<String>)>, Error> {
    let Some(bg) = csld.child("bg") else {
        return Ok(None);
    };
    let colour = first_color(canvas, bg)?.map(|(hex, _)| hex);
    let attrs = if let Some(props) = bg.child("bgPr") {
        fill(canvas, props)?
    } else {
        let reference = bg
            .child("bgRef")
            .map(|r| paint::color(canvas, r))
            .transpose()?
            .flatten();
        paint("fill", reference.as_ref())
    };
    Ok(Some((attrs, colour)))
}

/// A background body wrapped in an SVG scaled to the 1920 px stage.
fn svg(canvas: &Canvas, background: &str, body: &str, defs: &[String]) -> String {
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {STAGE_W} {}\" \
         preserveAspectRatio=\"none\"><defs>{}</defs><g transform=\"scale({})\">\
         <rect width=\"{}\" height=\"{}\" {background}/>{body}</g></svg>",
        compact(float(canvas.height) * canvas.scale),
        defs.concat(),
        decimal(canvas.scale),
        canvas.width,
        canvas.height
    )
}

/// The layout kind (`title`, `obj`, `twoObj`, `titleOnly`, ...): the file's `type`, or, when it
/// has none, what placeholders the layout has.
fn layout_type(layout: &Node, boxes: &Map<String, Value>) -> String {
    if let Some(kind) = layout.attr("type").filter(|k| !k.is_empty()) {
        return LAYOUT_TYPES
            .iter()
            .find(|(k, _)| *k == kind)
            .map_or(kind, |(_, v)| v)
            .to_owned();
    }
    if !boxes.contains_key("title") {
        return "other".to_owned();
    }
    if boxes.contains_key("subtitle") {
        return "title".to_owned();
    }
    let bodies = usize::from(boxes.contains_key("body")) + usize::from(boxes.contains_key("body2"));
    ["titleOnly", "obj", "twoObj"][bodies].to_owned()
}

/// Maps the deck's layout names (title, default, two-cols, code, section) to the first suitable
/// layout of the template: one of the matching type with a title. A template without one falls
/// back to its first layout with a title; one that marks no title at all (its headings are text
/// placeholders), for the names that hold a body, to its first layout of `content` (those with a
/// content placeholder), and then to its first layout.
fn aliases(layouts: &Map<String, Value>, content: &[String]) -> Value {
    let has_title = |layout: &Value| layout["boxes"].get("title").is_some();
    let first_title = layouts
        .iter()
        .find(|(_, layout)| has_title(layout))
        .map(|(name, _)| name.clone());
    let first = layouts.keys().next().cloned();
    let first_content = content.first().cloned();
    let pick = |kind: &str, holds_body: bool| {
        layouts
            .iter()
            .find(|(_, layout)| layout["type"] == kind && has_title(layout))
            .map(|(name, _)| name.clone())
            .or_else(|| first_title.clone())
            .or_else(|| holds_body.then(|| first_content.clone()).flatten())
            .or_else(|| first.clone())
    };
    json!({
        "title": pick("title", false),
        "default": pick("obj", true),
        "two-cols": pick("twoObj", true),
        "code": pick("titleOnly", true),
        "section": pick("secHead", false),
    })
}

/// The name of the layout of `theme` (a theme JSON) that a slide's `layout` value stands for: the
/// layout of that name, else the one the theme's aliases give it, else (for `default`) the first;
/// none when the theme has no layout for it. This is the lookup the slide view makes
/// (`themeLayout` in the page's `slides.js`), so a slide has the same layout on screen and in the
/// exported file.
pub(crate) fn layout_name<'a>(theme: &'a Value, layout: &str) -> Option<&'a str> {
    let layouts = theme["layouts"].as_object()?;
    let named = |name: &str| layouts.get_key_value(name).map(|(key, _)| key.as_str());
    named(layout)
        .or_else(|| theme["aliases"][layout].as_str().and_then(named))
        .or_else(|| {
            (layout == "default")
                .then(|| layouts.keys().next().map(String::as_str))
                .flatten()
        })
}

/// One slide master as the package holds it: its part, its XML, the colours and fonts of its theme
/// part and its layouts (part name, XML) in its order.
struct Master {
    part: String,
    xml: Node,
    theme: ThemeParts,
    layouts: Vec<(String, Node)>,
}

/// Every slide master of the presentation, in its order, found through the package's
/// relationships. A template may hold several (one for its cover layouts, one for its content
/// layouts...), each layout drawn on its own.
///
/// # Errors
/// The template has no master, or a master's parts are missing or not well-formed.
fn find_masters(
    package: &mut Package,
    presentation: &Node,
    main: &str,
) -> Result<Vec<Master>, Error> {
    let rels = package.rels(main)?;
    let ids: Vec<String> = presentation
        .at("sldMasterIdLst")
        .map_or_else(Vec::new, |list| {
            list.children("sldMasterId")
                .filter_map(|m| m.attr("r:id"))
                .map(str::to_owned)
                .collect()
        });
    if ids.is_empty() {
        return Err(Error::refused("the template has no slide master", 400));
    }
    let mut masters = Vec::new();
    for id in &ids {
        let part = rels
            .iter()
            .find(|r| &r.id == id)
            .map(|r| r.target.clone())
            .ok_or_else(|| Error::refused("the slide master's relationship is missing", 400))?;
        masters.push(read_master(package, part)?);
    }
    Ok(masters)
}

/// The master at part `part` with its theme and layouts read.
fn read_master(package: &mut Package, part: String) -> Result<Master, Error> {
    let master_rels = package.rels(&part)?;
    let xml = package.xml(&part)?;
    let layout_parts: Vec<String> = xml
        .at("sldLayoutIdLst")
        .map_or_else(Vec::new, |list| {
            list.children("sldLayoutId")
                .filter_map(|l| l.attr("r:id"))
                .map(str::to_owned)
                .collect()
        })
        .iter()
        .filter_map(|id| {
            master_rels
                .iter()
                .find(|r| &r.id == id)
                .map(|r| r.target.clone())
        })
        .collect();
    let theme_part = master_rels
        .iter()
        .find(|r| r.is("theme"))
        .map(|r| r.target.clone())
        .ok_or_else(|| Error::refused("the slide master has no theme", 400))?;
    let theme = theme_parts(&package.xml(&theme_part)?)?;
    let layouts = layout_parts
        .into_iter()
        .map(|name| package.xml(&name).map(|layout| (name, layout)))
        .collect::<Result<_, _>>()?;
    Ok(Master {
        part,
        xml,
        theme,
        layouts,
    })
}

/// The colour map of `master` (slide role to theme colour name).
///
/// # Errors
/// The master has no colour map.
fn clrmap_of(master: &Node) -> Result<HashMap<String, String>, Error> {
    Ok(master
        .child("clrMap")
        .ok_or_else(|| Error::refused("the slide master has no colour map", 400))?
        .attrs
        .iter()
        .cloned()
        .collect())
}

/// The height in stage pixels of a slide of `width` x `height` EMU, rounded half to even.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a stage height is a few thousand pixels"
)]
fn stage_height(width: i64, height: i64) -> i64 {
    (f64::from(STAGE_W) * float(height) / float(width)).round_ties_even() as i64
}

/// The `#RRGGBB` the colour role `role` (`bg1`, `tx1`) stands for through the master's `clrMap`.
fn slot(canvas: &Canvas, role: &str) -> Result<String, Error> {
    let fallback = if role == "bg1" { "lt1" } else { "dk1" };
    let name = canvas.clrmap.get(role).map_or(fallback, String::as_str);
    canvas.scheme.get(name).cloned().ok_or_else(|| {
        Error::refused(
            format!("the colour map names {name}, which the theme lacks"),
            400,
        )
    })
}

/// The master's background: its own, else the colour of the `bg1` slot.
fn master_background(
    canvas: &mut Canvas,
    master: &Node,
) -> Result<(String, Option<String>), Error> {
    if let Some(own) = background(
        canvas,
        master
            .child("cSld")
            .ok_or_else(|| Error::refused("the slide master has no cSld", 400))?,
    )? {
        return Ok(own);
    }
    let hex = slot(canvas, "bg1")?;
    let bad = || Error::refused(format!("the background colour {hex:?} is not RRGGBB"), 400);
    let byte = |at: usize| -> Result<f64, Error> {
        hex.get(at..at + 2)
            .and_then(|b| u8::from_str_radix(b, 16).ok())
            .map(f64::from)
            .ok_or_else(bad)
    };
    let colour = (hex_color([byte(0)?, byte(2)?, byte(4)?]), 1.0);
    Ok((
        paint("fill", Some(&colour)),
        Some(format!("#{}", hex.to_uppercase())),
    ))
}

/// The tokens of a theme: the colours, the two fonts, the page background and the text colour;
/// a value that is not of its token's shape is left out, as nothing else may reach the CSS.
fn tokens(
    canvas: &Canvas,
    fonts: &Fonts,
    background: Option<&String>,
) -> Result<Map<String, Value>, Error> {
    let mut all: Vec<(String, String)> = SCHEME[..11]
        .iter()
        .map(|name| ((*name).to_owned(), canvas.scheme[*name].to_uppercase()))
        .map(|(name, hex)| (format!("--{name}"), format!("#{hex}")))
        .collect();
    all.push(("--font-head".into(), fonts.head.clone()));
    all.push(("--font-body".into(), fonts.body.clone()));
    all.push((
        "--bg".into(),
        background.map_or("#FFFFFF".to_owned(), |b| b.to_uppercase()),
    ));
    all.push((
        "--fg".into(),
        format!("#{}", slot(canvas, "tx1")?.to_uppercase()),
    ));
    Ok(all
        .into_iter()
        .filter(|(key, value)| {
            if key.starts_with("--font") {
                font_ok(value)
            } else {
                hex_ok(value)
            }
        })
        .map(|(key, value)| (key, Value::String(value)))
        .collect())
}

/// The theme JSON of top-level pictures: `{name, x, y, w, h, href, ratio}` with the frame in percent
/// of the stage and `ratio` the drawn width over height; a cropped picture also has its `crop`
/// `[left, top, right, bottom]` as fractions of the picture.
fn pictures_json<'a>(canvas: &Canvas, pictures: impl Iterator<Item = &'a Picture>) -> Vec<Value> {
    let percent = |value: i64, whole: i64| round_to(float(value) / float(whole) * 100.0, 2);
    pictures
        .map(|picture| {
            let [x, y, w, h] = picture.frame;
            let mut value = json!({
                "name": picture.key,
                "x": percent(x, canvas.width),
                "y": percent(y, canvas.height),
                "w": percent(w, canvas.width),
                "h": percent(h, canvas.height),
                "href": picture.href,
                "ratio": round_to(float(w) / float(h), 4),
            });
            if let Some(crop) = picture.crop_fractions() {
                value["crop"] = json!(crop);
            }
            value
        })
        .collect()
}

/// What a master draws on its own: its background SVG, its boxes and its background colour.
struct MasterLook {
    background: String,
    boxes: Map<String, Value>,
    colour: Option<String>,
}

/// The contrast WCAG asks of body text (level AA): text below it is hard to read.
const READABLE_CONTRAST: f64 = 4.5;

/// The WCAG relative luminance of `#RRGGBB`, or `None` for another shape.
fn luminance(hex: &str) -> Option<f64> {
    let digits = hex.strip_prefix('#').filter(|d| d.len() == 6)?;
    let channel = |at: usize| -> Option<f64> {
        let value = f64::from(u8::from_str_radix(digits.get(at..at + 2)?, 16).ok()?) / 255.0;
        Some(if value <= 0.039_28 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        })
    };
    Some(0.2126 * channel(0)? + 0.7152 * channel(2)? + 0.0722 * channel(4)?)
}

/// The WCAG contrast ratio of two `#RRGGBB` colours (1 when either is of another shape).
fn contrast(one: &str, other: &str) -> f64 {
    match (luminance(one), luminance(other)) {
        (Some(a), Some(b)) => (a.max(b) + 0.05) / (a.min(b) + 0.05),
        _ => 1.0,
    }
}

/// The text colour of a layout on background `bg`: the first of `preferred` (the text colour of
/// the colour map, then the layout's own text boxes) that reads on it, else the most readable of
/// the theme's dark and light colours `fallback`. A template may draw a background in its text
/// colour, writing its own text in boxes of another; text outside those boxes needs a colour too.
fn readable_on(bg: &str, preferred: impl Iterator<Item = String>, fallback: &[String]) -> String {
    let mut first = None;
    for colour in preferred {
        if contrast(&colour, bg) >= READABLE_CONTRAST {
            return colour;
        }
        first.get_or_insert(colour);
    }
    fallback
        .iter()
        .max_by(|a, b| contrast(a, bg).total_cmp(&contrast(b, bg)))
        .cloned()
        .or(first)
        .unwrap_or_default()
}

/// Draw `master` and add each of its layouts to `drawn` under the layout's name, with the
/// master's shapes beneath its own, the boxes it inherits from the master, and the `--bg` and
/// `--fg` of its background and of its text (`readable_on`); the names of the layouts that hold a
/// content placeholder go to `content`. A name that several layouts share keeps the last (the
/// export's `layout_named` takes the same one). `canvas` holds the master's colours.
///
/// # Errors
/// A part lacks what `PowerPoint` requires of it (a shape tree, a `cSld`), or a picture is missing.
fn draw_master(
    canvas: &mut Canvas,
    master: &Master,
    drawn: &mut Map<String, Value>,
    content: &mut Vec<String>,
) -> Result<MasterLook, Error> {
    canvas.enter(&master.part)?;
    let tree = master
        .xml
        .at("cSld/spTree")
        .ok_or_else(|| Error::refused("the slide master has no shape tree", 400))?;
    let (master_fill, master_colour) = master_background(canvas, &master.xml)?;
    let master_art = shapes::artwork(canvas, tree)?;
    let master_defs = std::mem::take(&mut canvas.defs);
    let fonts = &master.theme.fonts;
    let text = format!("#{}", slot(canvas, "tx1")?.to_uppercase());
    // a number drawn as a text box on the master shows on the layouts that show the master's art
    let master_number = number_box(canvas, tree, &master.xml, fonts)?;
    let master_extents = shapes::extents(tree)?;
    // the theme's own dark and light colours, the last choice for readable text
    let scheme_text: Vec<String> = ["dk1", "lt1", "dk2", "lt2"]
        .iter()
        .filter_map(|name| canvas.scheme.get(*name))
        .map(|hex| format!("#{}", hex.to_uppercase()))
        .collect();
    for (name, layout) in &master.layouts {
        canvas.enter(name)?;
        let csld = layout
            .child("cSld")
            .ok_or_else(|| Error::refused(format!("{name} has no cSld"), 400))?;
        let own = background(canvas, csld)?;
        let layout_tree = csld
            .child("spTree")
            .ok_or_else(|| Error::refused(format!("{name} has no shape tree"), 400))?;
        let art = shapes::artwork(canvas, layout_tree)?;
        let defs = [master_defs.clone(), std::mem::take(&mut canvas.defs)].concat();
        let mut placeholders = boxes(canvas, layout_tree, &master.xml, Some(tree), fonts)?;
        let master_visible = layout.attr("showMasterSp") != Some("0");
        if master_visible && !placeholders.contains_key("slide_number") {
            placeholders.extend(master_number.clone());
        }
        let fill_of_layout = own.as_ref().map_or(&master_fill, |own| &own.0);
        // a picture background has no colour of its own: the master's stands for it
        let colour = own
            .as_ref()
            .and_then(|own| own.1.clone())
            .or_else(|| master_colour.clone())
            .map(|hex| hex.to_uppercase());
        let shown_master = if master_visible {
            &master_art.without_pictures
        } else {
            ""
        };
        let master_pictures: &[Picture] = if master_visible {
            &master_art.pictures
        } else {
            &[]
        };
        let box_colour = |role: &str| placeholders.get(role)?["color"].as_str().map(str::to_owned);
        let fg = colour.as_deref().map_or_else(
            || text.clone(),
            |bg| {
                readable_on(
                    bg,
                    [Some(text.clone()), box_colour("body"), box_colour("title")]
                        .into_iter()
                        .flatten(),
                    &scheme_text,
                )
            },
        );
        if !placeholders.contains_key("footer") {
            let art = [
                if master_visible {
                    &master_extents[..]
                } else {
                    &[]
                },
                &shapes::extents(layout_tree)?,
            ]
            .concat();
            let strip = footer_strip(canvas, &art, &placeholders, (&fg, colour.as_deref()), fonts)?;
            placeholders.insert("footer".to_owned(), strip);
        }
        if holds_content(layout_tree) {
            content.push(csld.attr("name").unwrap_or_default().to_owned());
        }
        let layout_tokens: Map<String, Value> = [("--bg", colour), ("--fg", Some(fg))]
            .into_iter()
            .filter_map(|(key, value)| Some((key.to_owned(), Value::String(value?))))
            .filter(|(_, value)| value.as_str().is_some_and(hex_ok))
            .collect();
        drawn.insert(
            csld.attr("name").unwrap_or_default().to_owned(),
            json!({
                "type": layout_type(layout, &placeholders),
                "background": svg(canvas, fill_of_layout, &format!("{shown_master}{}", art.without_pictures), &defs),
                "boxes": placeholders,
                "pictures": pictures_json(canvas, master_pictures.iter().chain(&art.pictures)),
                "slots": slots(canvas, layout_tree, &master.xml, Some(tree), fonts)?,
                "tokens": layout_tokens,
            }),
        );
    }
    Ok(MasterLook {
        background: svg(canvas, &master_fill, &master_art.whole, &master_defs),
        boxes: boxes(canvas, tree, &master.xml, None, fonts)?,
        colour: master_colour,
    })
}

/// The theme JSON of the template `path` and the constructs it holds that are only approximated
/// (counted by kind).
fn build(path: &Path) -> Result<(Value, std::collections::BTreeMap<String, u32>), Error> {
    let shown = path.display();
    let size = std::fs::metadata(path)
        .map_err(|defect| Error::refused(format!("cannot read {shown}: {defect}"), 400))?
        .len();
    if size > MAX_BYTES {
        return Err(Error::refused(
            format!("template is larger than {} MB", MAX_BYTES >> 20),
            400,
        ));
    }
    let bytes = std::fs::read(path)
        .map_err(|defect| Error::refused(format!("cannot read {shown}: {defect}"), 400))?;
    let sha256 = format!("{:x}", Sha256::digest(&bytes));
    let mut package = Package::open(bytes)?;
    let main = package
        .rels("")?
        .into_iter()
        .find(|rel| rel.is("officeDocument"))
        .ok_or_else(|| Error::refused(format!("{shown} is not a presentation"), 400))?
        .target;
    let presentation = package.xml(&main)?;
    let masters = find_masters(&mut package, &presentation, &main)?;
    let (width, height) = match presentation.child("sldSz") {
        Some(size) => (required_num(size, "cx")?, required_num(size, "cy")?),
        None => return Err(Error::refused("the template declares no slide size", 400)),
    };
    let mut canvas = Canvas::new(HashMap::new(), HashMap::new(), width, height);
    canvas.attach(package);
    let mut drawn = Map::new();
    let mut content = Vec::new();
    // the first master gives the theme's own look: its background, boxes, colours and fonts
    let mut first = None;
    for master in &masters {
        canvas.scheme.clone_from(&master.theme.scheme);
        canvas.clrmap = clrmap_of(&master.xml)?;
        let look = draw_master(&mut canvas, master, &mut drawn, &mut content)?;
        if first.is_none() {
            let tokens = tokens(&canvas, &master.theme.fonts, look.colour.as_ref())?;
            first = Some((look, tokens));
        }
    }
    let (look, mut tokens) = first.ok_or_else(|| Error::Internal("no master was drawn".into()))?;
    let aliases = aliases(&drawn, &content);
    // the slides' own background and text are those of the layout a plain slide takes
    if let Some(own) = aliases["default"]
        .as_str()
        .and_then(|name| drawn.get(name)?["tokens"].as_object())
    {
        tokens.extend(own.clone());
    }
    let stats = canvas.stats.clone();
    let file = path
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let stem = path
        .file_stem()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    Ok((
        json!({
            "name": stem,
            "source": {"file": file, "sha256": sha256},
            "stage": {"w": STAGE_W, "h": stage_height(width, height)},
            "tokens": tokens,
            "master": {"background": look.background, "boxes": look.boxes},
            "aliases": aliases,
            "layouts": drawn,
        }),
        stats,
    ))
}

/// The theme JSON of the `.pptx` file at `path`. Only the latest (path, modification time) is
/// kept in memory.
///
/// # Errors
/// The file is not a presentation, is larger than 50 MB or does not fit; the message names it.
pub fn load_theme(path: &Path) -> Result<Value, Error> {
    cached(&CACHE, path)
}

/// `load_theme` over the cache `cache`.
fn cached(cache: &Cache, path: &Path) -> Result<Value, Error> {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let modified = std::fs::metadata(&path)
        .and_then(|meta| meta.modified())
        .map_err(|defect| {
            Error::refused(format!("cannot read {}: {defect}", path.display()), 400)
        })?;
    let key = (path, modified);
    let mut cache = cache.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, theme)) = cache.as_ref().filter(|(cached, _)| *cached == key) {
        return Ok(theme.clone());
    }
    let theme = build(&key.0)?.0;
    *cache = Some((key, theme.clone()));
    Ok(theme)
}

#[cfg(test)]
pub(crate) mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap is the test's failure")]

    pub(crate) mod fixtures;

    use self::fixtures::{
        BAND_TOP, LAYOUT_PICTURE, SLIDE_TITLE, TINY, corp_shaped, corp_with_layout_picture,
        corp_with_slide_title, repacked, two_masters,
    };
    use super::*;

    /// The theme the Python importer made of `TINY`, the independent reference of the value tests.
    const TINY_THEME: &str = include_str!("../../../tests/fixtures/tiny.theme.json");

    /// Writes `bytes` to a fresh file called `name` in a new folder and returns its path.
    fn planted(folder: &tempfile_like::Dir, name: &str, bytes: &[u8]) -> PathBuf {
        let path = folder.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    /// A folder that is removed when it goes out of scope.
    mod tempfile_like {
        use std::path::{Path, PathBuf};

        pub struct Dir(PathBuf);

        impl Dir {
            pub fn new(tag: &str) -> Dir {
                let path = std::env::temp_dir()
                    .join(format!("skyde-slides-pptx-{tag}-{}", std::process::id()));
                std::fs::create_dir_all(&path).unwrap();
                Dir(path)
            }

            pub fn path(&self) -> &Path {
                &self.0
            }
        }

        impl Drop for Dir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
    }

    fn tiny_theme(tag: &str) -> (Value, tempfile_like::Dir, PathBuf) {
        let folder = tempfile_like::Dir::new(tag);
        let path = planted(&folder, "tiny.pptx", TINY);
        (load_theme(&path).unwrap(), folder, path)
    }

    fn svg_shape_count(svg: &str) -> usize {
        svg.matches("data-s=").count()
    }

    #[test]
    fn a_slides_layout_value_finds_its_layout_by_name_then_alias_then_first() {
        let theme = json!({
            "layouts": {"Cover": {}, "Body": {}},
            "aliases": {"title": "Cover", "two-cols": null},
        });
        assert_eq!(layout_name(&theme, "Body"), Some("Body"));
        assert_eq!(layout_name(&theme, "title"), Some("Cover"));
        assert_eq!(layout_name(&theme, "default"), Some("Cover"));
        assert_eq!(layout_name(&theme, "two-cols"), None);
        assert_eq!(layout_name(&theme, ""), None);
        assert_eq!(layout_name(&json!({}), "default"), None);
    }

    #[test]
    fn a_small_template_loads_with_its_stage_size_and_is_cached() {
        let folder = tempfile_like::Dir::new("cache");
        let path = planted(&folder, "tiny.pptx", TINY);
        let cache = Cache::new(None);
        let theme = cached(&cache, &path).unwrap();
        assert_eq!(theme["name"], "tiny");
        assert_eq!(theme["stage"]["w"], 1920);
        assert_eq!(theme["stage"]["h"], stage_height(9_144_000, 6_858_000));
        assert_eq!(theme["source"]["sha256"].as_str().unwrap().len(), 64);
        assert_eq!(theme["source"]["file"], "tiny.pptx");
        // a second load is answered from the cache: a marker planted in it comes back
        {
            let mut kept = cache.lock().unwrap_or_else(PoisonError::into_inner);
            kept.as_mut().unwrap().1["name"] = json!("cached");
        }
        assert_eq!(cached(&cache, &path).unwrap()["name"], "cached");
    }

    /// `svg` without the groups that draw an uncropped picture (`<g ...><image .../></g>`).
    fn without_picture_groups(svg: &str) -> String {
        let mut rest = svg.to_owned();
        while let Some(at) = rest.find("<image ") {
            let start = rest[..at].rfind("<g data-s=\"1\"").unwrap();
            let end = at + rest[at..].find("</g>").unwrap() + "</g>".len();
            rest.replace_range(start..end, "");
        }
        rest
    }

    #[test]
    fn the_theme_equals_the_one_the_python_importer_made() {
        let (theme, _folder, _path) = tiny_theme("golden");
        let golden: Value = serde_json::from_str(TINY_THEME).unwrap();
        let mut theme = theme;
        let mut golden = golden;
        // the reference draws the layouts' pictures into their backgrounds; now the page draws
        // them from `pictures`, which the tests of their own pin
        for layout in golden["layouts"].as_object_mut().unwrap().values_mut() {
            let drawn = layout["background"].as_str().unwrap();
            layout["background"] = json!(without_picture_groups(drawn));
        }
        // the sha256 and the file name are of the planted copy, the same bytes
        theme["source"]["file"] = golden["source"]["file"].clone();
        // the reference predates the layouts' own tokens: with one master each layout's text
        // colour is the theme's, and its background colour is its own or the master's
        for layout in theme["layouts"].as_object_mut().unwrap().values_mut() {
            let own = layout.as_object_mut().unwrap().remove("tokens").unwrap();
            assert_eq!(own["--fg"], golden["tokens"]["--fg"]);
            assert!(hex_ok(own["--bg"].as_str().unwrap()));
            // nor does it have the layouts' slots and pictures, which the tests of their own pin
            for member in ["slots", "pictures"] {
                assert!(
                    layout
                        .as_object_mut()
                        .unwrap()
                        .remove(member)
                        .unwrap()
                        .is_array()
                );
            }
        }
        assert_eq!(theme, golden);
    }

    #[test]
    fn tiny_aliases_resolve_by_type() {
        let (theme, _folder, _path) = tiny_theme("aliases");
        for (alias, kind) in [
            ("title", "title"),
            ("default", "obj"),
            ("two-cols", "twoObj"),
            ("code", "titleOnly"),
            ("section", "secHead"),
        ] {
            let layout = theme["aliases"][alias].as_str().unwrap();
            assert_eq!(theme["layouts"][layout]["type"], kind, "{alias}");
        }
    }

    #[test]
    fn a_small_templates_shapes_render_with_their_colour_transforms() {
        let (theme, folder, path) = tiny_theme("shapes");
        let top = theme["layouts"]["Title Only"]["background"]
            .as_str()
            .unwrap();
        // bg1 (white) lumMod 50% is 50% grey on the master; tx1 (black) lumOff 25% is #404040
        assert!(
            theme["master"]["background"]
                .as_str()
                .unwrap()
                .contains("fill=\"#808080\"")
        );
        assert!(top.contains("fill=\"#404040\"") && top.contains("rx="));
        assert!(top.contains("<polygon") && top.contains("<path"));
        // the master's picture is a piece the page draws, not part of the background
        assert!(!top.contains("<image"));
        assert!(
            theme["layouts"]["Title Only"]["pictures"][0]["href"]
                .as_str()
                .unwrap()
                .starts_with("data:image/png;base64,")
        );
        assert!(top.contains("scale(2 2)")); // group: ext 1000 / chExt 500
        assert!(top.contains("unsupported prst: star5"));
        assert_eq!(build(&path).unwrap().1["star5"], 1);
        drop(folder);
        let blank = theme["layouts"]["Blank"]["background"].as_str().unwrap();
        assert_eq!(svg_shape_count(blank), 0); // showMasterSp="0": no master shapes
        // the master draws three shapes (rect, triangle, grouped hexagon) besides its picture, the
        // layout two
        assert_eq!(svg_shape_count(top), 3 + 2);
    }

    #[test]
    fn a_picture_saved_as_svg_alone_draws_the_part_its_svg_extension_names() {
        // PowerPoint writes an SVG picture without a raster fallback as a blip with no r:embed of
        // its own, the part named on the blip's SVG extension instead
        let svg_only = repacked(
            |name, bytes| {
                if name != "ppt/slideMasters/slideMaster1.xml" {
                    return bytes;
                }
                String::from_utf8(bytes)
                    .unwrap()
                    .replace(
                        "<a:blip r:embed=\"rId13\"/>",
                        "<a:blip><a:extLst><a:ext uri=\"{96DAC541-7B7A-43D3-8B79-37D633B846F1}\">\
                     <asvg:svgBlip xmlns:asvg=\"http://schemas.microsoft.com/office/drawing/2016/\
                     SVG/main\" r:embed=\"rId13\"/></a:ext></a:extLst></a:blip>",
                    )
                    .into_bytes()
            },
            vec![],
        );
        let folder = tempfile_like::Dir::new("svg-only");
        let theme = load_theme(&planted(&folder, "svg.pptx", &svg_only)).unwrap();
        let (reference, _folder, _path) = tiny_theme("svg-reference");
        // the reference is the same picture named on the blip itself
        assert_eq!(
            theme["master"]["background"],
            reference["master"]["background"]
        );
    }

    #[test]
    fn each_layout_takes_the_background_and_text_colour_of_its_own_master() {
        let folder = tempfile_like::Dir::new("two-masters");
        let theme = load_theme(&planted(&folder, "two.pptx", &two_masters())).unwrap();
        let golden: Value = serde_json::from_str(TINY_THEME).unwrap();
        let reference = &golden["tokens"];
        // the second master's layout: its master's solid background and text in lt1
        let dark = &theme["layouts"]["Dark Title Only"];
        assert_eq!(dark["tokens"]["--bg"], "#102030");
        assert_eq!(dark["tokens"]["--fg"], reference["--lt1"]);
        assert!(
            dark["background"]
                .as_str()
                .unwrap()
                .contains("fill=\"#102030\"")
        );
        assert_eq!(dark["type"], "titleOnly");
        // the first master's layouts and the theme's own tokens are as before
        assert_eq!(
            theme["layouts"]["Title Only"]["tokens"]["--fg"],
            reference["--dk1"]
        );
        assert_eq!(theme["tokens"], golden["tokens"]);
        assert_eq!(theme["aliases"], golden["aliases"]);
    }

    #[test]
    fn text_on_a_background_of_its_own_colour_takes_a_readable_one() {
        // WCAG's own figures: black on white is 21:1, a colour on itself 1:1
        assert!((contrast("#000000", "#FFFFFF") - 21.0).abs() < 1e-9);
        assert!((contrast("#12303F", "#12303F") - 1.0).abs() < 1e-9);
        let scheme = ["#12303F".to_owned(), "#E8E8E3".to_owned()];
        let navy = || ["#12303F".to_owned()].into_iter();
        // the colour map's text reads on white: it stays
        assert_eq!(readable_on("#FFFFFF", navy(), &scheme), "#12303F");
        // on navy, the layout's own white text box wins over the theme's colours
        let with_box = ["#12303F".to_owned(), "#FFFFFF".to_owned()].into_iter();
        assert_eq!(readable_on("#12303F", with_box, &scheme), "#FFFFFF");
        // with no readable box, the most readable theme colour
        assert_eq!(readable_on("#12303F", navy(), &scheme), "#E8E8E3");
    }

    #[test]
    fn a_template_that_marks_no_title_maps_body_names_to_its_first_content_layout() {
        let layouts = json!({
            "COVER": {"type": "other", "boxes": {"body": {}}},
            "CONTENT": {"type": "other", "boxes": {"body": {}}},
        });
        let layouts = layouts.as_object().unwrap();
        let mapped = aliases(layouts, &["CONTENT".to_owned()]);
        for name in ["default", "code", "two-cols"] {
            assert_eq!(mapped[name], "CONTENT", "{name}");
        }
        assert_eq!(mapped["title"], "COVER");
        assert_eq!(mapped["section"], "COVER");
    }

    #[test]
    fn tiny_boxes_inherit_master_position() {
        let (theme, _folder, _path) = tiny_theme("boxes");
        let own = &theme["layouts"]["Title Only"]["boxes"]["title"];
        let master = &theme["master"]["boxes"]["title"];
        // 'Title Only' title lost its xfrm: it takes the master title's position
        for key in ["x", "y", "w", "h"] {
            assert_eq!(own[key], master[key], "{key}");
        }
        assert!(master["size"].as_f64().unwrap() > 0.0);
    }

    fn corp_theme(tag: &str) -> (Value, tempfile_like::Dir) {
        let folder = tempfile_like::Dir::new(tag);
        let theme = load_theme(&planted(&folder, "corp.pptx", &corp_shaped())).unwrap();
        (theme, folder)
    }

    /// A frame of EMU numbers on the 12192000 x 6858000 slide as the percents the theme gives.
    fn percents([x, y, w, h]: [i64; 4]) -> [f64; 4] {
        let percent = |value: i64, whole: i64| float(value) / float(whole) * 100.0;
        [
            percent(x, 12_192_000),
            percent(y, 6_858_000),
            percent(w, 12_192_000),
            percent(h, 6_858_000),
        ]
    }

    /// Asserts that the slot `slot` has the frame `emu` (EMU), to the two decimals the theme keeps.
    fn assert_frame(slot: &Value, emu: [i64; 4]) {
        let given = ["x", "y", "w", "h"].map(|key| slot[key].as_f64().unwrap());
        for (given, wanted) in given.into_iter().zip(percents(emu)) {
            assert!((given - wanted).abs() <= 0.0051, "{given} against {wanted}");
        }
    }

    #[test]
    fn each_layout_lists_its_text_placeholders_as_slots_in_order() {
        let (theme, _folder) = corp_theme("slots");
        let names = |layout: &str| -> Vec<String> {
            theme["layouts"][layout]["slots"]
                .as_array()
                .unwrap()
                .iter()
                .map(|slot| slot["name"].as_str().unwrap().to_owned())
                .collect()
        };
        assert_eq!(names("Title Slide"), ["Title 1", "Subtitle 2"]);
        assert_eq!(
            names("Two Content"),
            ["Title 1", "Content Placeholder 2", "Content Placeholder 3"]
        );
        // the picture placeholder is no text slot
        assert_eq!(
            names("Picture with Caption"),
            ["Title 1", "Text Placeholder 3"]
        );
        assert_eq!(theme["layouts"]["Blank"]["slots"], json!([]));
        // the frames are the placeholders' own offsets and extents (EMU in the template's XML)
        let two = &theme["layouts"]["Two Content"]["slots"];
        assert_frame(&two[0], [457_200, 274_638, 8_229_600, 1_143_000]);
        assert_frame(&two[2], [4_648_200, 1_600_200, 4_038_600, 4_525_963]);
        // text style comes down the chain: the title in the head font, the body in the body font
        assert_eq!(two[0]["font"], "head");
        assert_eq!(two[1]["font"], "body");
    }

    #[test]
    fn a_body_typed_title_is_a_slot_under_its_own_name() {
        let folder = tempfile_like::Dir::new("slide_title");
        let path = planted(&folder, "corp.pptx", &corp_with_slide_title());
        let theme = load_theme(&path).unwrap();
        let slots = theme["layouts"]["Title Only"]["slots"].as_array().unwrap();
        let (name, frame, _) = SLIDE_TITLE;
        assert_eq!(slots[0]["name"], "Title 1");
        assert_eq!(slots[1]["name"], name);
        assert_frame(&slots[1], frame);
    }

    /// The frame (EMU) of the picture `tiny.pptx` draws on its master.
    const MASTER_PICTURE: [i64; 4] = [10, 10, 300_000, 300_000];

    #[test]
    fn a_layout_lists_its_masters_pictures_then_its_own_with_frames_and_the_background_omits_them()
    {
        let folder = tempfile_like::Dir::new("pictures");
        let theme =
            load_theme(&planted(&folder, "corp.pptx", &corp_with_layout_picture())).unwrap();
        let layout = &theme["layouts"]["Title Only"];
        let pictures = layout["pictures"].as_array().unwrap();
        let names: Vec<&str> = pictures
            .iter()
            .map(|p| p["name"].as_str().unwrap())
            .collect();
        // a name with a space is written with a dash, as a deck's template key spells it
        assert_eq!(names, ["pic", "Layout-Logo"]);
        assert_frame(&pictures[0], MASTER_PICTURE);
        assert_frame(&pictures[1], LAYOUT_PICTURE.1);
        let [_, _, w, h] = LAYOUT_PICTURE.1;
        let ratio = pictures[1]["ratio"].as_f64().unwrap();
        assert!((ratio - float(w) / float(h)).abs() < 1e-4, "{ratio}");
        assert!(
            pictures[1]["href"]
                .as_str()
                .unwrap()
                .starts_with("data:image/png;base64,")
        );
        // the master's picture is cropped 22.388 % at the top and the bottom: carried, not baked
        let crop = pictures[0]["crop"].as_array().unwrap();
        let crop: Vec<f64> = crop.iter().map(|c| c.as_f64().unwrap()).collect();
        assert_eq!(crop, [0.0, 0.22388, 0.0, 0.22388]);
        assert!(pictures[1].get("crop").is_none());
        let background = layout["background"].as_str().unwrap();
        assert!(!background.contains("<image"), "{background}");
        // the master's own background is as drawn before: its picture is still in it
        assert!(
            theme["master"]["background"]
                .as_str()
                .unwrap()
                .contains("<image")
        );
    }

    #[test]
    fn a_layout_that_hides_the_masters_shapes_lists_none_of_its_pictures() {
        let (theme, _folder) = corp_theme("hidden-master");
        assert_eq!(theme["layouts"]["Blank"]["pictures"], json!([]));
        assert_eq!(
            theme["layouts"]["Title Only"]["pictures"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn a_cropped_picture_draws_the_window_srcrect_names_stretched_to_its_frame() {
        let (theme, _folder) = corp_theme("crop");
        let background = theme["master"]["background"].as_str().unwrap();
        // ECMA-376 20.1.8.55: t=b=22388 hundred-thousandths leave 1 - 2 * 0.22388 = 0.55224
        assert!(
            background.contains("viewBox=\"0 0.22388 1 0.55224\""),
            "{background}"
        );
        // the 300000 EMU frame is the viewport the window is stretched to
        assert!(background.contains("<svg width=\"300000\" height=\"300000\""));
    }

    #[test]
    fn an_uncropped_picture_is_drawn_whole_without_a_viewport() {
        let (theme, _folder, _path) = tiny_theme("whole");
        let background = theme["master"]["background"].as_str().unwrap();
        assert!(background.contains("<image href="), "{background}");
        assert!(!background.contains("<svg width"), "{background}");
    }

    #[test]
    fn a_page_number_text_box_is_the_slide_number_box_of_the_master_and_its_layouts() {
        let (theme, _folder) = corp_theme("number");
        // the numbers of the template's own XML: offset 11744979 x 6448012 and size 350417 x
        // 276999 EMU on a 12192000 x 6858000 slide; its run is 12 pt in bg1 = E8E8E3, Arial
        let stage_w = theme["stage"]["w"].as_f64().unwrap();
        let twelve_points = 12.0 * 12700.0 * stage_w / 12_192_000.0;
        let boxes = [
            &theme["master"]["boxes"],
            &theme["layouts"]["Title and Content"]["boxes"],
        ];
        for boxes in boxes {
            let number = &boxes["slide_number"];
            assert_eq!(number["x"], 96.33);
            assert_eq!(number["y"], 94.02);
            assert_eq!(number["w"], 2.87);
            assert_eq!(number["h"], 4.04);
            assert_eq!(number["color"], "#E8E8E3");
            assert_eq!(number["align"], "r");
            assert_eq!(number["font"], "Arial");
            assert!((number["size"].as_f64().unwrap() - twelve_points).abs() < 0.1);
        }
    }

    #[test]
    fn a_layout_that_hides_the_masters_art_does_not_inherit_its_page_number() {
        let (theme, _folder) = corp_theme("hidden-number");
        // "Blank" has showMasterSp="0"
        assert!(
            theme["layouts"]["Blank"]["boxes"]
                .get("slide_number")
                .is_none()
        );
    }

    #[test]
    fn a_layout_without_a_footer_gets_a_strip_above_the_band_aligned_with_its_body() {
        let (theme, _folder) = corp_theme("footer");
        let height = 6_858_000.0;
        let layout = &theme["layouts"]["Title and Content"]["boxes"];
        let strip = &layout["footer"];
        let (top, bottom) = (
            strip["y"].as_f64().unwrap() / 100.0 * height,
            (strip["y"].as_f64().unwrap() + strip["h"].as_f64().unwrap()) / 100.0 * height,
        );
        // the band of the template's art starts at BAND_TOP: the strip ends above it, on the slide
        assert!(top >= 0.0 && bottom <= float(BAND_TOP) + 1.0);
        assert!(
            bottom > float(BAND_TOP) - 0.05 * height,
            "just above the band"
        );
        assert_eq!(strip["x"], layout["body"]["x"]);
        assert_eq!(strip["w"], layout["body"]["w"]);
        assert_eq!(strip["align"], "l");
        // 60 % of the layout's text colour over its background, in a #RRGGBB
        let colour = strip["color"].as_str().unwrap();
        assert!(hex_ok(colour), "{colour}");
    }

    #[test]
    fn a_footer_the_layout_has_is_kept() {
        let (theme, _folder, _path) = tiny_theme("own-footer");
        // TINY's layouts carry python-pptx's own footer placeholders
        let own = &theme["layouts"]["Title and Content"]["boxes"]["footer"];
        let master = &theme["master"]["boxes"]["footer"];
        for key in ["x", "y", "w", "h"] {
            assert_eq!(own[key], master[key], "{key}");
        }
    }

    #[test]
    fn hostile_tokens_dropped_size_cap_and_single_entry_cache() {
        let evil = repacked(
            |name, bytes| {
                if !name.starts_with("ppt/theme/") {
                    return bytes;
                }
                let text = String::from_utf8(bytes).unwrap();
                let text = text.replace("val=\"4F81BD\"", "val=\"red; } body{display:none} /*\"");
                text.replacen(
                    "typeface=\"Calibri\"",
                    "typeface=\"x&quot;; } body{display:none} .y{a:&quot;\"",
                    1,
                )
                .into_bytes()
            },
            vec![],
        );
        let folder = tempfile_like::Dir::new("evil");
        let path = planted(&folder, "evil.pptx", &evil);
        let cache = Cache::new(None);
        let theme = cached(&cache, &path).unwrap();
        let tokens = theme["tokens"].as_object().unwrap();
        assert!(!tokens.contains_key("--accent1") && !tokens.contains_key("--font-head"));
        assert!(tokens.contains_key("--dk1"));
        assert!(
            tokens
                .iter()
                .all(|(key, value)| key.starts_with("--font") || hex_ok(value.as_str().unwrap()))
        );
        // a file over the size cap is refused by name
        let big = planted(
            &folder,
            "big.pptx",
            &vec![0; usize::try_from(MAX_BYTES).unwrap() + 1],
        );
        let refused = format!("{:?}", cached(&cache, &big).unwrap_err());
        assert!(refused.contains("larger than 50 MB"), "{refused}");
        // only the latest template is kept
        cached(&cache, &planted(&folder, "tiny.pptx", TINY)).unwrap();
        let kept = cache.lock().unwrap_or_else(PoisonError::into_inner);
        assert_eq!(kept.as_ref().unwrap().1["name"], "tiny");
    }

    #[test]
    fn a_file_that_is_not_a_presentation_is_refused_by_name() {
        let folder = tempfile_like::Dir::new("bad");
        let path = planted(&folder, "bad.pptx", b"not a pptx");
        assert!(format!("{:?}", load_theme(&path).unwrap_err()).contains("not an Office package"));
        let missing = folder.path().join("nope.pptx");
        assert!(format!("{:?}", load_theme(&missing).unwrap_err()).contains("nope.pptx"));
    }

    #[test]
    fn font_names_and_hex_tokens_keep_to_their_shapes() {
        assert!(font_ok("Calibri Light") && font_ok("+mj-lt") && font_ok("Noto Sans CJK"));
        assert!(!font_ok("") && !font_ok("a;b") && !font_ok(&"x".repeat(65)));
        assert!(hex_ok("#0E293C") && !hex_ok("#0e293c") && !hex_ok("0E293C") && !hex_ok("#12345"));
    }

    #[test]
    fn rounding_follows_the_exact_binary_value() {
        assert!((round_to(0.125, 2) - 0.12).abs() < 1e-12); // an exact tie goes to even
        assert!((round_to(12.345, 2) - 12.35).abs() < 1e-12); // 12.345 is just above the tie
        assert!((round_to(7.55, 1) - 7.5).abs() < 1e-12); // and 7.55 just below
    }
}
