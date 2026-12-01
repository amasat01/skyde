//! The shapes of one slide and their `DrawingML` markup: text boxes, filled shapes, pictures and
//! lines, each placed in EMU on the slide.

use std::fmt::Write as _;

use crate::themes::pptx::xml::escape;

/// A stretch of text in one format.
#[derive(Clone, Debug)]
pub struct Run {
    /// The text.
    pub text: String,
    /// The size in points; none inherits (text in a placeholder takes the layout's).
    pub size: Option<f64>,
    /// Bold.
    pub bold: bool,
    /// Italic.
    pub italic: bool,
    /// The typeface: a name, or a theme font (`+mj-lt`, `+mn-lt`); none inherits.
    pub font: Option<String>,
    /// The typeface is monospace: a viewer without it falls back to a monospace font.
    pub fixed_pitch: bool,
    /// The colour as `RRGGBB`; none inherits.
    pub color: Option<String>,
}

/// A paragraph: its runs, and the list level when it is a list item.
///
/// The level matters in a placeholder, where the layout's list style draws the marker; a text box
/// has the marker written into its text.
#[derive(Clone, Debug, Default)]
pub struct Para {
    /// The runs.
    pub runs: Vec<Run>,
    /// The list level (0 is the outermost) of a list item; none for any other paragraph.
    pub level: Option<u8>,
    /// The paragraph's `algn` (`l`, `ctr`, `r` or `just`) when the deck sets one.
    pub align: Option<&'static str>,
}

impl From<Vec<Run>> for Para {
    fn from(runs: Vec<Run>) -> Para {
        Para {
            runs,
            ..Para::default()
        }
    }
}

/// How a shape is filled.
#[derive(Clone, Debug)]
pub enum Fill {
    /// The theme's first accent colour, as an unstyled shape is drawn.
    Accent,
    /// Not filled.
    Nothing,
    /// A solid `RRGGBB`.
    Solid(String),
    /// A two-stop linear gradient; the angle is clockwise from the left, in degrees.
    Gradient(f64, [String; 2]),
}

/// How a shape's outline is drawn.
#[derive(Clone, Debug)]
pub enum Outline {
    /// No line.
    Nothing,
    /// A line with its own colour (`RRGGBB`) and width (points); the theme's accent when no colour.
    Drawn(Option<String>, Option<f64>),
}

/// What a shape is.
#[derive(Clone, Debug)]
pub enum Kind {
    /// A text box.
    TextBox,
    /// A preset geometry (`rect`, `roundRect`, `ellipse`, `wedgeRoundRectCallout`).
    Auto(&'static str),
    /// A picture: the relationship id of its image and the cropped fractions (left, top, right,
    /// bottom).
    Picture(String, [f64; 4]),
    /// A straight line; `true` draws an arrowhead at its end.
    Line(bool),
    /// Text in a placeholder of the slide's layout, which gives it its place and look. The
    /// frame is written only when `placed`: the box has a place of its own.
    Placeholder {
        /// The placeholder's `type` attribute in the layout; none when it names none.
        kind: Option<String>,
        /// The placeholder's `idx` attribute in the layout.
        idx: Option<String>,
        /// Whether the frame replaces the layout's place.
        placed: bool,
    },
}

/// One shape of a slide.
#[derive(Clone, Debug)]
pub struct Shape {
    /// What it is.
    pub kind: Kind,
    /// Left, top, width and height in EMU. A line may have a negative width or height: it runs
    /// from the top-left corner to the opposite one, flipped.
    pub frame: [i64; 4],
    /// Rotation in degrees clockwise.
    pub rotation: f64,
    /// Fill (ignored by pictures and lines).
    pub fill: Fill,
    /// Outline (ignored by text boxes and pictures).
    pub outline: Outline,
    /// Opacity in percent when the shape is faded; none when opaque.
    pub opacity: Option<f64>,
    /// The paragraphs of text.
    pub paras: Vec<Para>,
    /// Whether the paragraphs are centred in a shape (as text in a filled shape is).
    pub centred: bool,
    /// The text's vertical `anchor` (`t`, `ctr` or `b`) when the deck sets one.
    pub anchor: Option<&'static str>,
}

impl Shape {
    /// A shape of `kind` at `frame` with no text, fill or outline.
    #[must_use]
    pub fn new(kind: Kind, frame: [i64; 4]) -> Shape {
        Shape {
            kind,
            frame,
            rotation: 0.0,
            fill: Fill::Nothing,
            outline: Outline::Nothing,
            opacity: None,
            paras: Vec::new(),
            centred: false,
            anchor: None,
        }
    }
}

/// EMU of a length in points (truncated, as the Office libraries count).
#[expect(
    clippy::cast_possible_truncation,
    reason = "a line width is a few points"
)]
fn emu(points: f64) -> i64 {
    (points * 12700.0) as i64
}

/// Hundredths of a point, as a run's size is counted.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a font size is a few hundred points"
)]
fn hundredths(points: f64) -> i64 {
    (points * 100.0).round() as i64
}

/// The thousandths of a percent (or of a degree's 60th) `OOXML` counts opacity and angles in.
#[expect(clippy::cast_possible_truncation, reason = "opacity is 0..100000")]
fn thousandths(percent: f64) -> i64 {
    (percent * 1000.0).round() as i64
}

fn colour(hex: &str, alpha: Option<f64>) -> String {
    match alpha {
        Some(percent) => {
            format!(
                "<a:srgbClr val=\"{hex}\"><a:alpha val=\"{}\"/></a:srgbClr>",
                thousandths(percent)
            )
        }
        None => format!("<a:srgbClr val=\"{hex}\"/>"),
    }
}

fn fill_xml(fill: &Fill, opacity: Option<f64>) -> String {
    match fill {
        Fill::Accent => "<a:solidFill><a:schemeClr val=\"accent1\"/></a:solidFill>".to_owned(),
        Fill::Nothing => "<a:noFill/>".to_owned(),
        Fill::Solid(hex) => format!("<a:solidFill>{}</a:solidFill>", colour(hex, opacity)),
        Fill::Gradient(angle, stops) => format!(
            "<a:gradFill rotWithShape=\"1\"><a:gsLst><a:gs pos=\"0\">{}</a:gs><a:gs pos=\"100000\">{}\
             </a:gs></a:gsLst><a:lin ang=\"{}\" scaled=\"0\"/></a:gradFill>",
            colour(&stops[0], opacity),
            colour(&stops[1], opacity),
            thousandths(*angle * 60.0)
        ),
    }
}

fn outline_xml(outline: &Outline, arrow: bool) -> String {
    let Outline::Drawn(hex, width) = outline else {
        return "<a:ln><a:noFill/></a:ln>".to_owned();
    };
    let width = width.map_or(String::new(), |points| format!(" w=\"{}\"", emu(points)));
    let paint = hex.as_ref().map_or_else(
        || "<a:schemeClr val=\"accent1\"><a:shade val=\"50000\"/></a:schemeClr>".to_owned(),
        |hex| colour(hex, None),
    );
    let head = if arrow {
        "<a:tailEnd type=\"triangle\"/>"
    } else {
        ""
    };
    format!("<a:ln{width}><a:solidFill>{paint}</a:solidFill>{head}</a:ln>")
}

fn run_xml(run: &Run) -> String {
    let mut attrs = " lang=\"en-US\"".to_owned();
    if let Some(size) = run.size {
        let _ = write!(attrs, " sz=\"{}\"", hundredths(size));
    }
    if run.bold {
        attrs.push_str(" b=\"1\"");
    }
    if run.italic {
        attrs.push_str(" i=\"1\"");
    }
    let mut inner = String::new();
    if let Some(hex) = &run.color {
        let _ = write!(inner, "<a:solidFill>{}</a:solidFill>", colour(hex, None));
    }
    if let Some(font) = &run.font {
        // pitchFamily 49 is fixed pitch (0x01) in the modern family (0x30)
        let pitch = if run.fixed_pitch {
            " pitchFamily=\"49\""
        } else {
            ""
        };
        let _ = write!(inner, "<a:latin typeface=\"{}\"{pitch}/>", escape(font));
    }
    format!(
        "<a:r><a:rPr{attrs} dirty=\"0\">{inner}</a:rPr><a:t>{}</a:t></a:r>",
        escape(&run.text)
    )
}

fn paragraphs_xml(paras: &[Para], centred: bool) -> String {
    let align_of = |para: Option<&Para>| match para.and_then(|para| para.align) {
        Some(algn) => format!("<a:pPr algn=\"{algn}\"/>"),
        None if centred => "<a:pPr algn=\"ctr\"/>".to_owned(),
        None => String::new(),
    };
    if paras.is_empty() {
        return format!(
            "<a:p>{}<a:endParaRPr lang=\"en-US\"/></a:p>",
            align_of(None)
        );
    }
    paras
        .iter()
        .map(|para| {
            let align = align_of(Some(para));
            let body = para
                .runs
                .iter()
                .map(run_xml)
                .collect::<Vec<String>>()
                .concat();
            format!("<a:p>{align}{body}</a:p>")
        })
        .collect::<Vec<String>>()
        .concat()
}

/// The paragraphs of text in a placeholder: a list item carries its level, whose marker the
/// layout draws; any other paragraph switches the marker off.
fn placeholder_paragraphs_xml(paras: &[Para]) -> String {
    paras
        .iter()
        .map(|para| {
            let algn = para
                .align
                .map_or(String::new(), |algn| format!(" algn=\"{algn}\""));
            let props = match para.level {
                Some(level) => format!("<a:pPr lvl=\"{level}\"{algn}/>"),
                None => format!("<a:pPr marL=\"0\" indent=\"0\"{algn}><a:buNone/></a:pPr>"),
            };
            let body = para
                .runs
                .iter()
                .map(run_xml)
                .collect::<Vec<String>>()
                .concat();
            format!("<a:p>{props}{body}</a:p>")
        })
        .collect::<Vec<String>>()
        .concat()
}

impl Shape {
    /// The `p:pic` of a picture whose image is the relationship `embed`, cropped by the fractions
    /// `crop` (left, top, right, bottom).
    fn picture_xml(&self, id: usize, embed: &str, crop: [f64; 4], xfrm: &str) -> String {
        let [left, top, right, bottom] = crop;
        let cropped = if crop.iter().any(|side| *side != 0.0) {
            let side = |name: &str, fraction: f64| {
                format!(" {name}=\"{}\"", thousandths(fraction * 100.0))
            };
            format!(
                "<a:srcRect{}{}{}{}/>",
                side("l", left),
                side("t", top),
                side("r", right),
                side("b", bottom)
            )
        } else {
            String::new()
        };
        let fade = self.opacity.map_or(String::new(), |percent| {
            format!("<a:alphaModFix amt=\"{}\"/>", thousandths(percent))
        });
        format!(
            "<p:pic><p:nvPicPr><p:cNvPr id=\"{id}\" name=\"Picture {id}\"/><p:cNvPicPr>\
             <a:picLocks noChangeAspect=\"1\"/></p:cNvPicPr><p:nvPr/></p:nvPicPr><p:blipFill>\
             <a:blip r:embed=\"{embed}\">{fade}</a:blip>{cropped}<a:stretch><a:fillRect/>\
             </a:stretch></p:blipFill><p:spPr>{xfrm}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom>\
             </p:spPr></p:pic>"
        )
    }

    /// The `p:sp`, `p:pic` or `p:cxnSp` element of this shape with the shape id `id`.
    #[must_use]
    pub fn xml(&self, id: usize) -> String {
        let [left, top, width, height] = self.frame;
        let (flip_h, flip_v) = (width < 0, height < 0);
        let (left, width) = if flip_h {
            (left + width, -width)
        } else {
            (left, width)
        };
        let (top, height) = if flip_v {
            (top + height, -height)
        } else {
            (top, height)
        };
        let mut attrs = String::new();
        if self.rotation != 0.0 {
            let _ = write!(attrs, " rot=\"{}\"", thousandths(self.rotation * 60.0));
        }
        if flip_h {
            attrs.push_str(" flipH=\"1\"");
        }
        if flip_v {
            attrs.push_str(" flipV=\"1\"");
        }
        let xfrm = format!(
            "<a:xfrm{attrs}><a:off x=\"{left}\" y=\"{top}\"/><a:ext cx=\"{width}\" cy=\"{height}\"/></a:xfrm>"
        );
        let geometry = |prst: &str| format!("<a:prstGeom prst=\"{prst}\"><a:avLst/></a:prstGeom>");
        match &self.kind {
            Kind::Picture(embed, crop) => self.picture_xml(id, embed, *crop, &xfrm),
            Kind::Placeholder { kind, idx, placed } => {
                let attr = |name: &str, value: &Option<String>| {
                    value
                        .as_ref()
                        .map_or(String::new(), |v| format!(" {name}=\"{}\"", escape(v)))
                };
                format!(
                    "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"Placeholder {id}\"/><p:cNvSpPr>\
                     <a:spLocks noGrp=\"1\"/></p:cNvSpPr><p:nvPr><p:ph{}{}/></p:nvPr></p:nvSpPr>\
                     <p:spPr>{}</p:spPr><p:txBody><a:bodyPr{}/><a:lstStyle/>{}</p:txBody></p:sp>",
                    attr("type", kind),
                    attr("idx", idx),
                    if *placed { xfrm.as_str() } else { "" },
                    self.anchor
                        .map_or(String::new(), |anchor| format!(" anchor=\"{anchor}\"")),
                    placeholder_paragraphs_xml(&self.paras)
                )
            }
            Kind::Line(arrow) => format!(
                "<p:cxnSp><p:nvCxnSpPr><p:cNvPr id=\"{id}\" name=\"Connector {id}\"/><p:cNvCxnSpPr/>\
                 <p:nvPr/></p:nvCxnSpPr><p:spPr>{xfrm}{}{}</p:spPr></p:cxnSp>",
                geometry("line"),
                outline_xml(&self.outline, *arrow)
            ),
            Kind::TextBox | Kind::Auto(_) => {
                let (name, flag, prst, props) = match &self.kind {
                    Kind::Auto(prst) => (
                        "Shape",
                        "",
                        *prst,
                        format!(
                            "{}{}",
                            fill_xml(&self.fill, self.opacity),
                            outline_xml(&self.outline, false)
                        ),
                    ),
                    _ => (
                        "TextBox",
                        " txBox=\"1\"",
                        "rect",
                        fill_xml(&self.fill, None),
                    ),
                };
                let body = if flag.is_empty() {
                    format!(
                        "<a:bodyPr wrap=\"square\" rtlCol=\"0\" anchor=\"{}\"/>",
                        self.anchor.unwrap_or("ctr")
                    )
                } else {
                    let anchor = self
                        .anchor
                        .map_or(String::new(), |anchor| format!(" anchor=\"{anchor}\""));
                    format!(
                        "<a:bodyPr wrap=\"square\" rtlCol=\"0\"{anchor}><a:spAutoFit/></a:bodyPr>"
                    )
                };
                format!(
                    "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"{name} {id}\"/><p:cNvSpPr{flag}/>\
                     <p:nvPr/></p:nvSpPr><p:spPr>{xfrm}{}{props}</p:spPr><p:txBody>{body}<a:lstStyle/>{}\
                     </p:txBody></p:sp>",
                    geometry(prst),
                    paragraphs_xml(&self.paras, self.centred)
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_runs_from_its_first_corner_and_flips_when_it_goes_back() {
        let mut line = Shape::new(Kind::Line(true), [500, 400, -300, -100]);
        line.outline = Outline::Drawn(Some("FF0000".into()), Some(2.25));
        let xml = line.xml(7);
        assert!(xml.contains("flipH=\"1\"") && xml.contains("flipV=\"1\""));
        assert!(xml.contains("<a:off x=\"200\" y=\"300\"/><a:ext cx=\"300\" cy=\"100\"/>"));
        assert!(xml.contains("w=\"28575\"") && xml.contains("tailEnd"));
    }

    #[test]
    fn a_placeholder_names_its_kind_and_writes_a_frame_only_when_placed() {
        let para = Para {
            runs: Vec::new(),
            level: Some(1),
            align: None,
        };
        let mut shape = Shape::new(
            Kind::Placeholder {
                kind: Some("body".into()),
                idx: Some("1".into()),
                placed: false,
            },
            [100, 200, 300, 400],
        );
        shape.paras = vec![para, Para::default()];
        let inherited = shape.xml(3);
        assert!(inherited.contains("<p:ph type=\"body\" idx=\"1\"/>"));
        assert!(inherited.contains("<p:spPr></p:spPr>") && !inherited.contains("xfrm"));
        assert!(inherited.contains("<a:pPr lvl=\"1\"/>") && inherited.contains("<a:buNone/>"));
        shape.kind = Kind::Placeholder {
            kind: None,
            idx: None,
            placed: true,
        };
        let moved = shape.xml(3);
        assert!(moved.contains("<p:ph/>"));
        assert!(moved.contains("<a:off x=\"100\" y=\"200\"/><a:ext cx=\"300\" cy=\"400\"/>"));
    }

    #[test]
    fn text_is_escaped_and_control_characters_never_reach_the_xml() {
        let run = Run {
            text: "a < b & \u{1b}[31mred".into(),
            size: Some(18.0),
            bold: false,
            italic: false,
            fixed_pitch: false,
            font: None,
            color: None,
        };
        let mut shape = Shape::new(Kind::TextBox, [0, 0, 10, 10]);
        shape.paras = vec![vec![run].into()];
        let xml = shape.xml(2);
        assert!(xml.contains("a &lt; b &amp; [31mred") && !xml.contains('\u{1b}'));
        assert!(xml.contains("sz=\"1800\"") && xml.contains("txBox=\"1\""));
    }
}
