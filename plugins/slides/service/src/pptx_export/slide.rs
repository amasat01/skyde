//! One slide: its items (text, shapes, pictures, code with its output, items without a native
//! form) turned into shapes placed on the slide, and its notes.

use std::collections::HashMap;
use std::path::Path;

use base64::Engine as _;
use serde_json::Value;
use sha2::{Digest, Sha256};
use skyde_service::Error;

use super::assemble::{Holder, Layout, NewSlide, image_extension};
use super::highlight::{Kind as Token, Palette, tokens};
use super::markup::{self, Line};
use super::shape::{Fill, Kind, Outline, Para, Run, Shape};

/// The page's look the text is drawn in: colours, fonts and syntax colours.
pub struct Style {
    /// The text colour (`RRGGBB`) the page shows.
    pub fg: Option<String>,
    /// The slide background colour.
    pub bg: Option<String>,
    /// The panel colour code boxes and unsupported items are drawn in.
    pub panel: Option<String>,
    /// The heading font's name, for a presentation written from nothing.
    pub head_name: String,
    /// The body font's name, for a presentation written from nothing.
    pub body_name: String,
    /// The monospace font of code.
    pub code_font: String,
    /// The syntax colours of code.
    pub palette: Palette,
    /// The width of the page's stage in px, which the page's sizes are in.
    pub stage_width: f64,
}

/// The stage width in px the page's sizes are in when the spec does not say (the page's default
/// 16:9 stage).
const DEFAULT_STAGE_WIDTH: f64 = 1920.0;
/// English metric units in a point.
const EMU_PER_POINT: f64 = 12700.0;

impl Style {
    /// The look the spec asks for; every part of it is optional.
    #[must_use]
    pub fn of(spec: &Value) -> Style {
        let colour = |key: &str| spec[key].as_str().and_then(markup::rgb);
        let font = |key: &str, default: &str| {
            spec["fonts"][key]
                .as_str()
                .filter(|f| !f.is_empty())
                .unwrap_or(default)
                .to_owned()
        };
        let fg = colour("fg");
        Style {
            palette: Palette::of(spec.get("hl"), fg.as_deref()),
            fg,
            bg: colour("bg"),
            panel: colour("panel"),
            head_name: font("head", "Calibri"),
            body_name: font("body", "Calibri"),
            code_font: font("code", "Courier New"),
            stage_width: spec["stage"]["w"]
                .as_f64()
                .filter(|w| *w > 0.0)
                .unwrap_or(DEFAULT_STAGE_WIDTH),
        }
    }
}

/// The pictures of the whole presentation, each kept once.
#[derive(Default)]
pub struct Media {
    /// Extension and bytes of each picture.
    pub items: Vec<(&'static str, Vec<u8>)>,
    known: HashMap<String, usize>,
}

impl Media {
    fn add(&mut self, bytes: Vec<u8>) -> Result<usize, Error> {
        let extension = image_extension(&bytes)?;
        let key = format!("{:x}", Sha256::digest(&bytes));
        let next = self.items.len();
        let index = *self.known.entry(key).or_insert(next);
        if index == next {
            self.items.push((extension, bytes));
        }
        Ok(index)
    }
}

/// A point in percent of the slide.
type Point = (f64, f64);

/// A rectangle in percent of the slide.
#[derive(Clone, Copy)]
struct Rect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

impl Rect {
    fn of(value: &Value) -> Result<Rect, Error> {
        let part = |key: &str| {
            value[key]
                .as_f64()
                .ok_or_else(|| Error::refused(format!("a rect without a number {key}"), 400))
        };
        Ok(Rect {
            x: part("x")?,
            y: part("y")?,
            w: part("w")?,
            h: part("h")?,
        })
    }

    /// `stage` with each member the page's partial rect `value` names.
    fn over(stage: Rect, value: &Value) -> Rect {
        let part = |key: &str, default: f64| value[key].as_f64().unwrap_or(default);
        Rect {
            x: part("x", stage.x),
            y: part("y", stage.y),
            w: part("w", stage.w),
            h: part("h", stage.h),
        }
    }
}

/// Where an item is placed: the page's `stage` rect (where the slide view lays it out) with each
/// member the item's own `rect` sets over it, so an item the user placed matches exactly. None when
/// the page posted neither; a partial own rect then has nothing to complete it and is refused.
fn place_of(item: &Value) -> Result<Option<Rect>, Error> {
    let stage = item["stage"]
        .is_object()
        .then(|| Rect::of(&item["stage"]))
        .transpose()?;
    Ok(match (item["rect"].is_object(), stage) {
        (true, Some(stage)) => Some(Rect::over(stage, &item["rect"])),
        (true, None) => Some(Rect::of(&item["rect"])?),
        (false, stage) => stage,
    })
}

/// The rect the page measured for a picture (`value`), else `place`; a refusal names `what` when
/// there is neither.
fn measured(value: &Value, place: Option<Rect>, what: &str) -> Result<Rect, Error> {
    if value.is_object() {
        Rect::of(value)
    } else {
        placed(place, what)
    }
}

/// `place`, or a refusal naming what has none.
fn placed(place: Option<Rect>, what: &str) -> Result<Rect, Error> {
    place.ok_or_else(|| {
        Error::refused(
            format!("{what} has no place: the export post gives neither its rect nor its stage"),
            400,
        )
    })
}

/// `percent` of `whole` EMU, truncated to a whole EMU as the Office libraries count.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    reason = "a slide is far below 2^53 EMU"
)]
pub(super) fn percent_of(whole: i64, percent: f64) -> i64 {
    (whole as f64 * percent / 100.0) as i64
}

/// The text of an option, whether the page sent it as a string or a number; none when empty.
fn option_text(opts: &Value, key: &str) -> Option<String> {
    text_of(&opts[key])
}

/// The text of a value, whether it is a string or a number; none when empty.
fn text_of(value: &Value) -> Option<String> {
    match value {
        Value::String(text) if !text.is_empty() => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

fn number(text: &str) -> Result<f64, Error> {
    text.trim()
        .parse()
        .map_err(|_| Error::refused(format!("not a number: {text:?}"), 400))
}

/// Everything one slide's items need while they are placed.
struct Builder<'a> {
    style: &'a Style,
    deck_dir: &'a Path,
    outputs: &'a Value,
    media: &'a mut Media,
    size: [i64; 2],
    items: &'a [Value],
    /// The slide's `template` post: the text style members `<role>_size`, `_color`, `_font`,
    /// `_bold`, `_align` and `_valign` of the layout's pieces (the slide's own `opts` win over them).
    template: &'a Value,
    /// Where each cell's output is drawn when the page placed it separately.
    output_rects: HashMap<String, Rect>,
    shapes: Vec<Shape>,
    slide_media: Vec<usize>,
    /// The placeholders of the slide's layout its text can fill.
    holders: &'a [Holder],
    /// The placeholder the slide's title goes in when the slide names one (`title_slot`), in
    /// place of the layout's title: no other box takes it.
    title_slot: Option<Holder>,
    /// The box and the shape of each placeholder (by `Holder::id`) that already holds text: later
    /// text of the same box joins it, and no other box takes the placeholder.
    filled: HashMap<(Option<String>, Option<String>), (String, usize)>,
}

/// Sets the typeface and the weight the template gives a piece on every run of `paras` that is not
/// code; a member that is absent leaves the run as it is.
/// The `algn` of a deck's `<piece>_align` (`left`, `center`, `right` or `justify`).
fn algn(name: &str) -> Option<&'static str> {
    match name {
        "left" => Some("l"),
        "center" => Some("ctr"),
        "right" => Some("r"),
        "justify" => Some("just"),
        _ => None,
    }
}

/// The `anchor` of a deck's `<piece>_valign` (`top`, `middle` or `bottom`).
fn anchor(name: &str) -> Option<&'static str> {
    match name {
        "top" => Some("t"),
        "middle" => Some("ctr"),
        "bottom" => Some("b"),
        _ => None,
    }
}

fn restyle(paras: &mut [Para], font: Option<&str>, bold: &Value) {
    let bold = bold
        .as_bool()
        .or_else(|| bold.as_str().map(|text| text == "true"));
    for run in paras
        .iter_mut()
        .flat_map(|para| para.runs.iter_mut())
        .filter(|run| !run.fixed_pitch)
    {
        if let Some(font) = font {
            run.font = Some(font.to_owned());
        }
        if let Some(bold) = bold {
            run.bold = bold;
        }
    }
}

/// The list level (0 is the outermost) of a list line: two spaces, or one tab, of indent per
/// level, at most the eight levels a presentation has.
fn list_level(line: &str) -> u8 {
    let width: usize = line
        .chars()
        .take_while(|c| c.is_whitespace())
        .map(|c| if c == '\t' { 2 } else { 1 })
        .sum();
    u8::try_from(width / 2).map_or(8, |level| level.min(8))
}

/// The role of the layout's placeholder a box's text goes in, as the layout lists them: the title,
/// the subtitle (of a title layout) or the first body for `body`, the first and the second body
/// for `left` and `right`.
fn holder_role(box_role: &str, holders: &[Holder]) -> Option<&'static str> {
    let wanted = match box_role {
        "title" => "title",
        "body" if holders.iter().any(|h| h.role == Some("subtitle")) => "subtitle",
        "body" | "left" => "body",
        "right" => "body2",
        _ => return None,
    };
    holders
        .iter()
        .find_map(|h| h.role.filter(|role| *role == wanted))
}

/// The slide `slide` of the deck `spec`, on the template layout `layout`: its shapes as XML, the
/// pictures they use and the notes. A text item with a `role` goes in the layout's placeholder
/// of that role, at the place the stage gives it; any other item is a free shape at its own rect.
/// A slide with a `title_slot` puts its title in the layout's placeholder of that name.
///
/// # Errors
/// An item does not fit what its kind needs, a picture is unreadable, or the layout has no
/// placeholder named `title_slot`.
pub fn build_slide(
    slide: &Value,
    style: &Style,
    deck_dir: &Path,
    outputs: &Value,
    media: &mut Media,
    size: [i64; 2],
    layout: &Layout,
) -> Result<NewSlide, Error> {
    let items = slide["items"]
        .as_array()
        .ok_or_else(|| Error::refused("a slide without an items list", 400))?;
    let title_slot = slide["title_slot"]
        .as_str()
        .map(|name| {
            layout
                .holders
                .iter()
                .find(|holder| holder.name == name)
                .cloned()
                .ok_or_else(|| {
                    Error::refused(
                        format!("the layout {} has no placeholder {name}", layout.name),
                        400,
                    )
                })
        })
        .transpose()?;
    let mut output_rects = HashMap::new();
    for item in items {
        if item["type"] == "output"
            && let Some(place) = place_of(item)?
            && let Some(id) = item["for"].as_str()
        {
            output_rects.insert(id.to_owned(), place);
        }
    }
    let mut builder = Builder {
        style,
        deck_dir,
        outputs,
        media,
        size,
        items,
        template: &slide["template"],
        output_rects,
        shapes: Vec::new(),
        slide_media: Vec::new(),
        holders: &layout.holders,
        title_slot,
        filled: HashMap::new(),
    };
    for item in items {
        builder.add(item)?;
    }
    let body: String = builder
        .shapes
        .iter()
        .enumerate()
        .map(|(index, shape)| shape.xml(index + 2))
        .collect();
    let notes = slide["notes"]
        .as_str()
        .filter(|text| !text.is_empty())
        .map(|text| text.lines().map(str::to_owned).collect());
    Ok(NewSlide {
        layout: layout.part.clone(),
        xml: slide_xml(&body),
        media: builder.slide_media,
        notes,
    })
}

fn slide_xml(shapes: &str) -> String {
    format!(
        "<p:sld xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
         xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" \
         xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"><p:cSld><p:spTree>\
         <p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr>\
         <a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/><a:chOff x=\"0\" y=\"0\"/>\
         <a:chExt cx=\"0\" cy=\"0\"/></a:xfrm></p:grpSpPr>{shapes}</p:spTree></p:cSld><p:clrMapOvr>\
         <a:masterClrMapping/></p:clrMapOvr></p:sld>"
    )
}

/// `text` without the mermaid fences (and what they hold) it contains.
fn without_mermaid(text: &str) -> String {
    let mut out = String::new();
    let mut lines = text.split_inclusive('\n').peekable();
    while let Some(line) = lines.next() {
        let opens = line
            .strip_prefix("```mermaid")
            .is_some_and(|rest| rest.trim().is_empty());
        if opens {
            let rest: Vec<&str> = lines.clone().collect();
            let closing = rest
                .iter()
                .position(|l| l.trim_end_matches(['\n', ' ', '\t']) == "```");
            if let Some(at) = closing {
                lines.nth(at);
                continue;
            }
        }
        out.push_str(line);
    }
    out
}

/// `text` without the ANSI colour sequences a terminal's output carries.
fn plain_output(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            out.push(c);
        } else if chars.peek() == Some(&'[') {
            chars.next();
            for next in chars.by_ref() {
                if next.is_ascii_alphabetic() || next == '~' {
                    break;
                }
            }
        }
    }
    out
}

impl Builder<'_> {
    /// A run of `text`. With a `size` in points it is set in the body font and the text colour;
    /// without one it is text in a placeholder, which takes the layout's font, size and colour
    /// except where `colour` says one.
    fn run(&self, text: &str, size: Option<f64>, colour: Option<&str>) -> Run {
        Run {
            text: text.to_owned(),
            size,
            bold: false,
            italic: false,
            fixed_pitch: false,
            font: size.map(|_| "+mn-lt".to_owned()),
            color: colour
                .map(str::to_owned)
                .or_else(|| size.and(self.style.fg.clone())),
        }
    }

    /// Points of the slide for `px` of the page's stage: the stage is as wide as the slide, so a
    /// template's 10 in slide scales the text down with its width.
    #[expect(clippy::cast_precision_loss, reason = "a slide is far below 2^53 EMU")]
    fn points(&self, px: f64) -> f64 {
        px * (self.size[0] as f64 / EMU_PER_POINT) / self.style.stage_width
    }

    fn mono(&self, text: &str, size: Option<f64>, colour: Option<&str>) -> Run {
        Run {
            font: Some(self.style.code_font.clone()),
            fixed_pitch: true,
            ..self.run(text, size, colour)
        }
    }

    fn frame(&self, rect: Rect) -> [i64; 4] {
        let [width, height] = self.size;
        [
            percent_of(width, rect.x),
            percent_of(height, rect.y),
            percent_of(width, rect.w),
            percent_of(height, rect.h),
        ]
    }

    /// The runs of one markdown line: its inline markup as formats, in `size` points.
    fn inline(
        &self,
        text: &str,
        size: Option<f64>,
        colour: Option<&str>,
    ) -> Result<Vec<Run>, Error> {
        let mut runs = Vec::new();
        for span in markup::spans(text) {
            let style = span.style.as_deref().unwrap_or_default();
            let mut run = if span.code {
                self.mono(&span.text, size, markup::rgb(style).as_deref().or(colour))
            } else {
                self.run(&span.text, size, markup::rgb(style).as_deref().or(colour))
            };
            run.bold = span.bold;
            run.italic = span.italic;
            if let Some(px) = markup::span_size(style)? {
                run.size = Some(self.points(px));
            }
            runs.push(run);
        }
        Ok(runs)
    }

    /// The paragraphs of markdown `md`, image lines skipped and a fenced block code in colour.
    ///
    /// With a `size` (a text box) headings are bold, larger and in the heading font and a list
    /// marker becomes a bullet character. Without one (a placeholder) the layout styles the
    /// text, and a list item is a paragraph of its level instead.
    fn markdown(
        &self,
        md: &str,
        size: Option<f64>,
        colour: Option<&str>,
    ) -> Result<Vec<Para>, Error> {
        let mut paras = Vec::new();
        let mut lines = md.lines();
        while let Some(line) = lines.next() {
            if line.trim_start().starts_with("```") {
                // a fenced block runs to its closing fence (or the end) and is code
                let code: Vec<&str> = lines
                    .by_ref()
                    .take_while(|l| !l.trim_start().starts_with("```"))
                    .collect();
                paras.extend(self.code_paragraphs(&code.join("\n"), size));
                continue;
            }
            if line.trim().is_empty() || markup::has_image(line) {
                continue;
            }
            paras.push(match markup::classify(line) {
                Line::Heading(_, text) if size.is_none() => self.inline(text, None, colour)?.into(),
                Line::Heading(level, text) => {
                    let points = match level {
                        1 => 36.0,
                        2 => 30.0,
                        3 => 26.0,
                        _ => 22.0,
                    };
                    let mut runs = self.inline(text, Some(points), colour)?;
                    for run in &mut runs {
                        run.bold = true;
                        run.font = Some("+mj-lt".to_owned());
                    }
                    runs.into()
                }
                Line::Bullet(text) if size.is_none() => Para {
                    runs: self.inline(text, None, colour)?,
                    level: Some(list_level(line)),
                    align: None,
                },
                Line::Bullet(text) => self
                    .inline(&format!("\u{2022} {text}"), size, colour)?
                    .into(),
                Line::Text(text) => self.inline(text, size, colour)?.into(),
            });
        }
        Ok(paras)
    }

    /// The paragraphs of `code`, one per line, its syntax in colour and every run monospace.
    fn code_paragraphs(&self, code: &str, size: Option<f64>) -> Vec<Para> {
        tokens(code)
            .into_iter()
            .map(|line| {
                line.into_iter()
                    .map(|(text, kind)| {
                        let mut run = self.mono(&text, size, self.style.palette.colour(kind));
                        run.italic = kind == Token::Comment;
                        run
                    })
                    .collect::<Vec<Run>>()
                    .into()
            })
            .collect()
    }

    /// Adds `shape`, to be placed with the item's rotation and fade.
    fn push(&mut self, shape: Shape) {
        self.shapes.push(shape);
    }

    /// A picture of `bytes` at `rect`; its image is kept once for the whole presentation.
    fn picture(&mut self, rect: Rect, bytes: Vec<u8>, crop: [f64; 4]) -> Result<(), Error> {
        let index = self.media.add(bytes)?;
        let at = self
            .slide_media
            .iter()
            .position(|m| *m == index)
            .unwrap_or_else(|| {
                self.slide_media.push(index);
                self.slide_media.len() - 1
            });
        let embed = format!("rId{}", 2 + at);
        self.push(Shape::new(Kind::Picture(embed, crop), self.frame(rect)));
        Ok(())
    }

    /// A picture from a `data:` URL, as the page renders icons, QR codes and diagrams.
    fn data_picture(&mut self, rect: Rect, url: &str) -> Result<(), Error> {
        let (_, data) = url
            .split_once(',')
            .ok_or_else(|| Error::refused("a picture is not a data: URL", 400))?;
        let clean: String = data.chars().filter(|c| !c.is_whitespace()).collect();
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(clean)
            .map_err(|defect| {
                Error::refused(format!("a picture's data is not base64: {defect}"), 400)
            })?;
        self.picture(rect, bytes, [0.0; 4])
    }

    /// Adds one item, then applies its `rotate` and `opacity` options to the shapes it created.
    fn add(&mut self, item: &Value) -> Result<(), Error> {
        let kind = item["type"]
            .as_str()
            .ok_or_else(|| Error::refused("an item without a type", 400))?;
        let opts = &item["opts"];
        let before = self.shapes.len();
        let is_shape = item["shape"].as_bool().unwrap_or(false);
        let is_icon = item["icon"].as_bool().unwrap_or(false);
        let place = place_of(item)?;
        if matches!(kind, "md" | "block") && !is_shape && !is_icon {
            self.text_item(item, place, opts)?;
        } else if kind == "block" && !is_icon {
            self.shape_item(item, place, opts)?;
        } else if label(kind, item, opts).is_some() || is_icon {
            self.placeholder_item(item, place, opts, kind)?;
        } else if kind == "cell" {
            self.cell_item(item, place)?;
        }
        let rotate = option_text(opts, "rotate").map_or(Ok(0.0), |t| markup::leading_number(&t))?;
        // a cell fades its panel, which this export does not draw: its content stays
        let opacity = match option_text(opts, "opacity") {
            Some(text) if kind != "cell" => markup::leading_number(&text)?,
            _ => 100.0,
        };
        for shape in &mut self.shapes[before..] {
            if rotate != 0.0 {
                shape.rotation = rotate.rem_euclid(360.0);
            }
            if opacity < 100.0 {
                shape.opacity = Some(opacity.max(0.0));
            }
        }
        Ok(())
    }
}

/// The label an item without a native form is drawn with, when `kind` is one.
fn label(kind: &str, item: &Value, opts: &Value) -> Option<String> {
    let text = |key: &str| {
        opts[key]
            .as_str()
            .map(str::to_owned)
            .or_else(|| opts[key].as_i64().map(|n| n.to_string()))
    };
    Some(match kind {
        "web" => {
            let target = match text("port") {
                Some(port) if !port.is_empty() => format!(":{port}"),
                _ => item["for"]
                    .as_str()
                    .filter(|f| !f.is_empty())
                    .unwrap_or("/")
                    .to_owned(),
            };
            format!("Live web view: {target}")
        }
        "embed" => format!(
            "Embedded view: {}/{}",
            text("plugin").unwrap_or_else(|| "None".to_owned()),
            text("view").unwrap_or_else(|| "None".to_owned())
        ),
        "gauges" => "Live gauges".to_owned(),
        "terminal" => "Terminal".to_owned(),
        "control" => format!("Control: {}", text("var").unwrap_or_default()),
        "qr" => "QR code (live during the show)".to_owned(),
        _ => return None,
    })
}

impl Builder<'_> {
    /// Markdown text with the images it references; a mermaid diagram becomes the page's picture
    /// of it, or a label. Text with a placeholder to fill goes there; otherwise it is a text box at
    /// `place`. Each image is at the rect the page measured for it (`images`, in the text's order),
    /// else at `place`; a diagram likewise at the page's `diagram`.
    fn text_item(&mut self, item: &Value, place: Option<Rect>, opts: &Value) -> Result<(), Error> {
        let text = item["text"].as_str().unwrap_or_default();
        let body = without_mermaid(text);
        let lines = body
            .lines()
            .filter(|line| !line.trim().is_empty() && !markup::has_image(line))
            .count();
        let role = item["role"].as_str();
        let holder = role.and_then(|role| self.claim(role));
        let member = |what: &str| {
            role.map_or(&Value::Null, |role| {
                &self.template[format!("{role}_{what}")]
            })
        };
        if lines > 0 {
            let size = match option_text(opts, "size").or_else(|| text_of(member("size"))) {
                Some(text) => Some(self.points(number(&text)?)),
                None => holder.is_none().then_some(18.0),
            };
            let colour = option_text(opts, "color")
                .or_else(|| text_of(member("color")))
                .and_then(|c| markup::rgb(&c));
            let mut paras = self.markdown(&body, size, colour.as_deref())?;
            restyle(
                &mut paras,
                text_of(member("font")).as_deref(),
                member("bold"),
            );
            let align = text_of(member("align")).and_then(|name| algn(&name));
            for para in &mut paras {
                para.align = align;
            }
            let anchor = text_of(member("valign")).and_then(|name| anchor(&name));
            if let Some((holder, role)) = holder.zip(role) {
                self.fill(&holder, role, paras, place, anchor);
            } else {
                let at = placed(place, "a text with no placeholder to fill")?;
                let mut shape = Shape::new(Kind::TextBox, self.frame(at));
                shape.paras = paras;
                shape.anchor = anchor;
                self.push(shape);
            }
        }
        if body != text {
            let at = measured(&item["diagram"], place, "a diagram")?;
            match item["pic"].as_str() {
                Some(url) => self.data_picture(at, url)?,
                None => self.label_box(at, "Diagram"),
            }
        }
        for (index, path) in markup::images(text).enumerate() {
            let full = self.deck_dir.join(path);
            // only files inside the deck folder: a deck must not pull other files into the export
            if full.is_file() && super::is_inside(self.deck_dir, &full) {
                let at = measured(&item["images"][index], place, path)?;
                let bytes = std::fs::read(&full).map_err(|defect| {
                    Error::refused(format!("cannot read {path}: {defect}"), 400)
                })?;
                self.picture(at, bytes, crop_of(opts)?)?;
            }
        }
        Ok(())
    }

    /// The placeholder of the layout the box `role` fills: the slide's `title_slot` for the title
    /// when it names one, else the one the layout lists for the role. None when the layout has
    /// none, when the slide reserves it for its title, or when another box already holds it.
    fn claim(&self, role: &str) -> Option<Holder> {
        let reserved = self.title_slot.as_ref();
        let holder = match reserved {
            Some(slot) if role == "title" => slot,
            _ => {
                let wanted = holder_role(role, self.holders)?;
                self.holders.iter().find(|h| h.role == Some(wanted))?
            }
        };
        let is_title_slot = reserved.is_some_and(|slot| slot.id() == holder.id());
        if reserved.is_some() && is_title_slot != (role == "title") {
            return None;
        }
        let free = self
            .filled
            .get(&holder.id())
            .is_none_or(|(holder_of, _)| holder_of == role);
        free.then(|| holder.clone())
    }

    /// Puts `paras` in `holder`, which the box `role` fills: a new shape at `place`, where the
    /// stage lays the text out (the layout's own frame when the post gives none), else the text
    /// joins what the box already put there.
    fn fill(
        &mut self,
        holder: &Holder,
        role: &str,
        paras: Vec<Para>,
        place: Option<Rect>,
        anchor: Option<&'static str>,
    ) {
        if let Some((_, at)) = self.filled.get(&holder.id()) {
            self.shapes[*at].paras.extend(paras);
            return;
        }
        let mut shape = Shape::new(
            Kind::Placeholder {
                kind: holder.kind.clone(),
                idx: holder.idx.clone(),
                placed: place.is_some(),
            },
            place.map_or([0; 4], |place| self.frame(place)),
        );
        shape.paras = paras;
        shape.anchor = anchor;
        self.filled
            .insert(holder.id(), (role.to_owned(), self.shapes.len()));
        self.push(shape);
    }

    /// A rounded rectangle in the panel colour with a one-line label.
    fn label_box(&mut self, rect: Rect, label: &str) {
        let mut shape = Shape::new(Kind::Auto("roundRect"), self.frame(rect));
        let fill = self
            .style
            .panel
            .clone()
            .unwrap_or_else(|| "E7E9EE".to_owned());
        shape.fill = Fill::Solid(fill);
        shape.paras = vec![
            vec![Run {
                color: Some(self.style.fg.clone().unwrap_or_else(|| "333333".to_owned())),
                ..self.run(label, Some(14.0), None)
            }]
            .into(),
        ];
        self.push(shape);
    }

    /// An item with no native form: the page's picture of it, else a labelled box, at `place`.
    fn placeholder_item(
        &mut self,
        item: &Value,
        place: Option<Rect>,
        opts: &Value,
        kind: &str,
    ) -> Result<(), Error> {
        let is_icon = item["icon"].as_bool().unwrap_or(false);
        let at = placed(place, kind)?;
        if let Some(url) = item["pic"].as_str() {
            return self.data_picture(at, url);
        }
        let text = if is_icon {
            format!("Icon: {}", opts["name"].as_str().unwrap_or_default())
        } else {
            label(kind, item, opts).unwrap_or_default()
        };
        self.label_box(at, &text);
        Ok(())
    }

    /// A shape block: a line or arrow, a connector between two items, or a filled shape with an
    /// optional first line of text.
    fn shape_item(&mut self, item: &Value, place: Option<Rect>, opts: &Value) -> Result<(), Error> {
        let kind = opts["kind"].as_str().unwrap_or("rect");
        let width = option_text(opts, "width").map_or(Ok(3.0), |t| number(&t))?;
        let stroke = option_text(opts, "stroke").and_then(|s| markup::rgb(&s));
        // the page's width is in stage pixels, 0.75 of a point
        let line = Outline::Drawn(stroke.clone(), Some(width * 0.75));
        match kind {
            "connector" => self.connector(opts, line),
            "line" | "arrow" => {
                let [x, y, w, h] = self.frame(placed(place, kind)?);
                let mut shape = Shape::new(Kind::Line(kind == "arrow"), [x, y, w, h]);
                shape.outline = line;
                self.push(shape);
                Ok(())
            }
            _ => self.filled_shape(item, place, opts, kind, stroke.map(|s| (s, width))),
        }
    }

    /// A straight line between the nearest edge midpoints of the two items the options name.
    fn connector(&mut self, opts: &Value, line: Outline) -> Result<(), Error> {
        let mut rects: HashMap<&str, Rect> = HashMap::new();
        for other in self.items {
            if let (Some(id), Some(place)) = (other["id"].as_str(), place_of(other)?) {
                rects.insert(id, place);
            }
        }
        let (Some(from), Some(to)) = (
            opts["from"].as_str().and_then(|id| rects.get(id)),
            opts["to"].as_str().and_then(|id| rects.get(id)),
        ) else {
            return Ok(());
        };
        let edges = |r: &Rect| {
            [
                (r.x + r.w / 2.0, r.y),
                (r.x + r.w / 2.0, r.y + r.h),
                (r.x, r.y + r.h / 2.0),
                (r.x + r.w, r.y + r.h / 2.0),
            ]
        };
        // distances in slide pixels (1920 x 1080), not percent, so 16:9 does not skew the choice
        let distance = |p: (f64, f64), q: (f64, f64)| {
            ((p.0 - q.0) * 19.2).powi(2) + ((p.1 - q.1) * 10.8).powi(2)
        };
        let mut best: Option<(Point, Point, f64)> = None;
        for p in edges(from) {
            for q in edges(to) {
                let d = distance(p, q);
                if best.is_none_or(|(_, _, shortest)| d < shortest) {
                    best = Some((p, q, d));
                }
            }
        }
        if let Some((start, end, _)) = best {
            let [x1, y1, _, _] = self.frame(Rect {
                x: start.0,
                y: start.1,
                w: 0.0,
                h: 0.0,
            });
            let [x2, y2, _, _] = self.frame(Rect {
                x: end.0,
                y: end.1,
                w: 0.0,
                h: 0.0,
            });
            let mut shape = Shape::new(Kind::Line(false), [x1, y1, x2 - x1, y2 - y1]);
            shape.outline = line;
            self.push(shape);
        }
        Ok(())
    }

    /// A rectangle, rounded rectangle, ellipse or callout, filled and outlined as the options say.
    fn filled_shape(
        &mut self,
        item: &Value,
        place: Option<Rect>,
        opts: &Value,
        kind: &str,
        stroke: Option<(String, f64)>,
    ) -> Result<(), Error> {
        let prst = match kind {
            "rounded" => "roundRect",
            "ellipse" => "ellipse",
            "callout" => "wedgeRoundRectCallout",
            _ => "rect",
        };
        let mut shape = Shape::new(Kind::Auto(prst), self.frame(placed(place, kind)?));
        let css = option_text(opts, "fill");
        let hexes = css.as_deref().map(markup::hex_colors).unwrap_or_default();
        shape.fill = match (
            css.as_deref()
                .map(markup::gradient_angle)
                .transpose()?
                .flatten(),
            hexes.as_slice(),
        ) {
            (Some(css_deg), [first, second, ..]) => {
                // css counts clockwise from up; the file counts clockwise from the right
                Fill::Gradient(
                    (css_deg - 90.0).rem_euclid(360.0),
                    [first.clone(), second.clone()],
                )
            }
            (_, [first, ..]) => Fill::Solid(first.clone()),
            _ => Fill::Accent,
        };
        if let Some((hex, width)) = stroke {
            shape.outline = Outline::Drawn(Some(hex), Some(width * 0.75));
        } else if opts["stroke"].as_str().is_some_and(|s| s != "none") {
            shape.outline = Outline::Drawn(None, None);
        }
        let text = item["text"].as_str().unwrap_or_default().trim();
        if let Some(first) = text.lines().next() {
            let colour = option_text(opts, "color").and_then(|c| markup::rgb(&c));
            shape.paras = vec![
                self.inline(first.trim(), Some(18.0), colour.as_deref())?
                    .into(),
            ];
            shape.centred = true;
        }
        self.push(shape);
        Ok(())
    }

    /// A code cell: its code in a box with its syntax in colour, and the last image or text
    /// output below it (or in the output's own rect).
    fn cell_item(&mut self, item: &Value, place: Option<Rect>) -> Result<(), Error> {
        let id = item["id"]
            .as_str()
            .ok_or_else(|| Error::refused("a cell without an id", 400))?;
        let place = placed(place, "a cell")?;
        let events = self.outputs[id].as_array().map_or(&[][..], Vec::as_slice);
        let png = output_picture(events)?;
        let text = output_text(events);
        let inline =
            (png.is_some() || !text.trim().is_empty()) && !self.output_rects.contains_key(id);
        let code_place = if inline {
            Rect {
                h: place.h / 2.0,
                ..place
            }
        } else {
            place
        };
        let mut code = Shape::new(Kind::TextBox, self.frame(code_place));
        code.paras = self.code_paragraphs(item["code"].as_str().unwrap_or_default(), Some(12.0));
        if let Some(panel) = &self.style.panel {
            code.fill = Fill::Solid(panel.clone());
        }
        self.push(code);
        if !self.output_rects.contains_key(id) && !inline {
            return Ok(());
        }
        let output_place = self.output_rects.get(id).copied().unwrap_or(Rect {
            y: place.y + place.h / 2.0,
            h: place.h / 2.0,
            ..place
        });
        if let Some(bytes) = png {
            self.picture(output_place, bytes, [0.0; 4])?;
        } else if !text.trim().is_empty() {
            let mut output = Shape::new(Kind::TextBox, self.frame(output_place));
            // at most 30 lines, set in from the code's edge
            output.paras = text
                .lines()
                .take(30)
                .map(|line| vec![self.mono(&format!("    {line}"), Some(11.0), None)].into())
                .collect();
            self.push(output);
        }
        Ok(())
    }
}

/// The crop of an image from the `crop=left,top,right,bottom` option (percent of each side).
fn crop_of(opts: &Value) -> Result<[f64; 4], Error> {
    let Some(text) = option_text(opts, "crop") else {
        return Ok([0.0; 4]);
    };
    let cuts: Vec<f64> = text
        .split(',')
        .map(|v| number(v).map(|n| n / 100.0))
        .collect::<Result<_, _>>()?;
    <[f64; 4]>::try_from(cuts)
        .map_err(|_| Error::refused("crop wants four values: left,top,right,bottom", 400))
}

/// The bytes of the first image among a cell's output events.
fn output_picture(events: &[Value]) -> Result<Option<Vec<u8>>, Error> {
    for event in events {
        let shows = matches!(
            event["type"].as_str(),
            Some("display_data" | "execute_result")
        );
        if let (true, Some(data)) = (shows, event["content"]["data"]["image/png"].as_str()) {
            let clean: String = data.chars().filter(|c| !c.is_whitespace()).collect();
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(clean)
                .map_err(|defect| {
                    Error::refused(format!("an output image is not base64: {defect}"), 400)
                })?;
            return Ok(Some(bytes));
        }
    }
    Ok(None)
}

/// The text of a cell's stream, result and error events, joined.
fn output_text(events: &[Value]) -> String {
    let mut text = String::new();
    for event in events {
        let kind = event["type"].as_str().unwrap_or_default();
        if !matches!(kind, "stream" | "execute_result" | "error") {
            continue;
        }
        let content = &event["content"];
        let own = content["text"].as_str().filter(|t| !t.is_empty());
        let plain = content["data"]["text/plain"]
            .as_str()
            .filter(|t| !t.is_empty());
        let error = (kind == "error").then(|| {
            format!(
                "{}: {}",
                content["ename"].as_str().unwrap_or("None"),
                content["evalue"].as_str().unwrap_or("None")
            )
        });
        text.push_str(&plain_output(
            &own.or(plain)
                .map(str::to_owned)
                .or(error)
                .unwrap_or_default(),
        ));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A layout with the placeholders `holders` (role and `type` attribute).
    fn layout(holders: &[(&'static str, &str)]) -> Layout {
        Layout {
            name: "Test".to_owned(),
            part: "ppt/slideLayouts/slideLayout1.xml".to_owned(),
            holders: holders
                .iter()
                .enumerate()
                .map(|(at, (role, kind))| Holder {
                    role: Some(role),
                    name: format!("Slot {at}"),
                    kind: Some((*kind).to_owned()),
                    idx: Some(at.to_string()),
                })
                .collect(),
            master: crate::pptx_export::assemble::Master::default(),
            pieces: Vec::new(),
        }
    }

    /// The XML of the slide `slide` on `layout`, 10 x 10 EMU units wide so percents are exact.
    fn slide_xml_of(slide: &Value, layout: &Layout) -> String {
        build_slide(
            slide,
            &Style::of(&json!({})),
            Path::new("."),
            &json!({}),
            &mut Media::default(),
            [1000, 2000],
            layout,
        )
        .expect("the slide builds")
        .xml
    }

    #[test]
    fn mermaid_fences_are_cut_out_and_other_fences_stay() {
        let text = "a\n```mermaid\ngraph TD\n```\nb\n```py\nx\n```\n```mermaid\nopen";
        assert_eq!(
            without_mermaid(text),
            "a\nb\n```py\nx\n```\n```mermaid\nopen"
        );
    }

    #[test]
    fn a_partial_own_rect_takes_the_rest_of_its_place_from_the_stage() {
        // the page places gauges by x and y only; the stage gives the size it lays them out at
        let slide = json!({"items": [{
            "type": "gauges",
            "rect": {"x": 75, "y": 30},
            "stage": {"x": 10, "y": 10, "w": 40, "h": 20},
            "opts": {},
        }]});
        let xml = slide_xml_of(&slide, &layout(&[]));
        assert!(
            xml.contains("<a:off x=\"750\" y=\"600\"/><a:ext cx=\"400\" cy=\"400\"/>"),
            "{xml}"
        );
    }

    #[test]
    fn an_item_with_no_place_and_no_placeholder_is_refused_by_name() {
        let slide = json!({"items": [{"type": "cell", "id": "c", "code": "1", "opts": {}}]});
        let refused = build_slide(
            &slide,
            &Style::of(&json!({})),
            Path::new("."),
            &json!({}),
            &mut Media::default(),
            [1000, 2000],
            &layout(&[]),
        );
        assert!(refused.is_err_and(|e| e.to_string().contains("a cell has no place")));
    }

    #[test]
    fn items_without_their_own_place_are_written_where_the_stage_lays_them_out() {
        let slide = json!({"items": [
            {"type": "md", "text": "one", "stage": {"x": 2, "y": 20, "w": 90, "h": 7}},
            {"type": "md", "text": "two", "stage": {"x": 2, "y": 30, "w": 90, "h": 7}},
            {"type": "cell", "id": "c", "code": "1", "stage": {"x": 3, "y": 50, "w": 60, "h": 30}},
        ]});
        let xml = slide_xml_of(&slide, &layout(&[]));
        for place in [
            "<a:off x=\"20\" y=\"400\"/><a:ext cx=\"900\" cy=\"140\"/>",
            "<a:off x=\"20\" y=\"600\"/><a:ext cx=\"900\" cy=\"140\"/>",
            "<a:off x=\"30\" y=\"1000\"/><a:ext cx=\"600\" cy=\"600\"/>",
        ] {
            assert!(xml.contains(place), "{place} in {xml}");
        }
    }

    #[test]
    fn terminal_colour_sequences_are_dropped_from_output() {
        assert_eq!(plain_output("\u{1b}[1;31mred\u{1b}[0m ok"), "red ok");
    }

    #[test]
    fn a_boxs_role_names_the_placeholder_of_the_layout_it_fills() {
        let title_layout = layout(&[("title", "ctrTitle"), ("subtitle", "subTitle")]);
        let two_cols = layout(&[("title", "title"), ("body", "body"), ("body2", "body")]);
        assert_eq!(holder_role("title", &title_layout.holders), Some("title"));
        assert_eq!(holder_role("body", &title_layout.holders), Some("subtitle"));
        assert_eq!(holder_role("left", &two_cols.holders), Some("body"));
        assert_eq!(holder_role("right", &two_cols.holders), Some("body2"));
        assert_eq!(holder_role("right", &title_layout.holders), None);
        assert_eq!(holder_role("cell", &two_cols.holders), None);
    }

    #[test]
    fn a_title_fills_its_placeholder_at_its_stage_place() {
        let slide = json!({
            "layout": "default",
            "items": [
                {"type": "md", "role": "title", "text": "# Hello **world**",
                 "stage": {"x": 10, "y": 20, "w": 50, "h": 5}},
                {"type": "md", "role": "body", "text": "- one\n  - two\nplain"},
            ],
        });
        let xml = slide_xml_of(&slide, &layout(&[("title", "title"), ("body", "body")]));
        assert!(xml.contains("<p:ph type=\"title\" idx=\"0\"/>"), "{xml}");
        assert!(xml.contains("<a:off x=\"100\" y=\"400\"/><a:ext cx=\"500\" cy=\"100\"/>"));
        // a post without a place for the body: its placeholder keeps the layout's
        assert_eq!(xml.matches("<a:xfrm").count(), 2, "{xml}");
        assert!(xml.contains("<p:ph type=\"body\" idx=\"1\"/>"));
        assert!(xml.contains("<a:pPr lvl=\"0\"/>") && xml.contains("<a:pPr lvl=\"1\"/>"));
        assert!(xml.contains(" b=\"1\"") && !xml.contains("sz="), "{xml}");
    }

    #[test]
    fn text_of_one_role_joins_in_order_and_a_missing_placeholder_leaves_a_free_text_box() {
        let slide = json!({
            "items": [
                {"type": "md", "role": "left", "text": "first"},
                {"type": "md", "role": "left", "text": "second"},
                {"type": "md", "role": "right", "text": "free",
                 "stage": {"x": 50, "y": 10, "w": 40, "h": 80}},
            ],
        });
        let xml = slide_xml_of(&slide, &layout(&[("body", "body")]));
        assert_eq!(xml.matches("<p:ph ").count(), 1, "{xml}");
        assert!(xml.find("first") < xml.find("second"), "{xml}");
        // the right box has no placeholder: a text box at the place the stage gave it
        assert!(xml.contains("txBox=\"1\"") && xml.contains("<a:off x=\"500\" y=\"200\"/>"));
        assert!(xml.contains("sz=\"1800\""));
    }

    #[test]
    fn a_title_without_a_title_placeholder_is_a_text_box_at_its_stage_place() {
        // a template whose titles are body-typed placeholders has no title holder: the title does
        // not take the body's placeholder
        let slide = json!({"items": [
            {"type": "md", "role": "title", "text": "# Head",
             "stage": {"x": 5, "y": 4, "w": 90, "h": 8}},
            {"type": "md", "role": "body", "text": "text"},
        ]});
        let xml = slide_xml_of(&slide, &layout(&[("body", "body")]));
        assert_eq!(xml.matches("<p:ph ").count(), 1, "{xml}");
        assert!(xml.contains("txBox=\"1\"") && xml.contains("<a:off x=\"50\" y=\"80\"/>"));
        assert!(xml.find("Head") < xml.find("text"), "{xml}");
    }

    /// A layout like a branded template's: a title placeholder, a body-typed placeholder named
    /// "Slide Title" (the first body of the layout) and a second text placeholder.
    fn layout_with_named_slots() -> Layout {
        let holder = |role, name: &str, kind: &str, idx: &str| Holder {
            role,
            name: name.to_owned(),
            kind: Some(kind.to_owned()),
            idx: Some(idx.to_owned()),
        };
        Layout {
            name: "Branded".to_owned(),
            part: "ppt/slideLayouts/slideLayout1.xml".to_owned(),
            holders: vec![
                holder(Some("title"), "Title 1", "title", "0"),
                holder(Some("body"), "Slide Title", "body", "18"),
                holder(Some("body2"), "Text 3", "body", "19"),
            ],
            master: crate::pptx_export::assemble::Master::default(),
            pieces: Vec::new(),
        }
    }

    #[test]
    fn a_title_with_a_slot_fills_the_named_placeholder_and_no_other_box_takes_it() {
        let slide = json!({"title_slot": "Slide Title", "items": [
            {"type": "md", "role": "body", "text": "text",
             "stage": {"x": 5, "y": 30, "w": 90, "h": 50}},
            {"type": "md", "role": "title", "text": "# Head",
             "stage": {"x": 5, "y": 4, "w": 90, "h": 8}},
        ]});
        let xml = slide_xml_of(&slide, &layout_with_named_slots());
        // the title is in the body-typed placeholder, at its stage place
        let slot = xml.find("<p:ph type=\"body\" idx=\"18\"/>").expect(&xml);
        assert!(xml.find("Head").expect(&xml) > slot, "{xml}");
        assert!(xml.contains("<a:off x=\"50\" y=\"80\"/>"), "{xml}");
        // the layout's own title placeholder is not used, the body did not take the slot
        assert_eq!(xml.matches("<p:ph ").count(), 1, "{xml}");
        assert!(!xml.contains("type=\"title\""), "{xml}");
        // the body is a text box at its stage place
        assert!(xml.contains("txBox=\"1\"") && xml.contains("<a:off x=\"50\" y=\"600\"/>"));
    }

    #[test]
    fn a_title_slot_the_layout_lacks_is_refused_by_name() {
        let slide = json!({"title_slot": "Nowhere", "items": []});
        let refused = build_slide(
            &slide,
            &Style::of(&json!({})),
            Path::new("."),
            &json!({}),
            &mut Media::default(),
            [1000, 2000],
            &layout_with_named_slots(),
        )
        .err()
        .expect("the slide is refused");
        assert_eq!(
            refused.to_string(),
            "the layout Branded has no placeholder Nowhere"
        );
    }

    #[test]
    fn a_box_without_a_placeholder_is_written_at_the_stage_place_of_its_item() {
        let slide = json!({
            "items": [{"type": "md", "role": "right", "text": "x",
                       "stage": {"x": 50, "y": 10, "w": 40, "h": 80}}],
        });
        let xml = slide_xml_of(&slide, &layout(&[]));
        assert!(xml.contains("<a:off x=\"500\" y=\"200\"/><a:ext cx=\"400\" cy=\"1600\"/>"));
    }

    #[test]
    fn a_list_level_counts_two_spaces_or_a_tab_and_stops_at_eight() {
        assert_eq!(list_level("- a"), 0);
        assert_eq!(list_level("  - a"), 1);
        assert_eq!(list_level("\t\t- a"), 2);
        assert_eq!(list_level(&format!("{}- a", " ".repeat(60))), 8);
    }
}
