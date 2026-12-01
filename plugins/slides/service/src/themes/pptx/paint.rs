//! Colours, fills and outlines of `DrawingML` as SVG attributes, and the state one theme build
//! keeps while it draws: the colour tables, the stage scale and the gradients defined so far.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;

use skyde_service::Error;

use super::package::{Package, Rel};
use super::xml::Node;
use crate::themes::{STAGE_W, hex_color};

/// The six colour elements of `DrawingML`.
const COLOURS: [&str; 6] = [
    "srgbClr",
    "sysClr",
    "schemeClr",
    "prstClr",
    "hslClr",
    "scrgbClr",
];

/// Dash presets as multiples of the line width.
const DASHES: [(&str, &str); 6] = [
    ("dash", "4 3"),
    ("sysDash", "3 1"),
    ("dot", "1 1"),
    ("sysDot", "1 1"),
    ("lgDash", "8 3"),
    ("dashDot", "4 3 1 3"),
];

/// An `i64` as the float the geometry computes in (EMU values are far below 2^53).
#[expect(clippy::cast_precision_loss, reason = "EMU values are far below 2^53")]
#[must_use]
pub fn float(value: i64) -> f64 {
    value as f64
}

/// The integer attribute `name` of `node`: 0 when absent or empty.
///
/// # Errors
/// The attribute is not a whole number.
pub fn num(node: &Node, name: &str) -> Result<i64, Error> {
    match node.attr(name) {
        None | Some("") => Ok(0),
        Some(text) => text.trim().parse().map_err(|_| {
            Error::refused(
                format!("{}@{name} is not a whole number: {text:?}", node.name),
                400,
            )
        }),
    }
}

/// The integer attribute `name` of `node`.
///
/// # Errors
/// The attribute is missing or not a whole number.
pub fn required_num(node: &Node, name: &str) -> Result<i64, Error> {
    if node.attr(name).is_none() {
        return Err(Error::refused(
            format!("{}@{name} is missing", node.name),
            400,
        ));
    }
    num(node, name)
}

/// A number as an SVG attribute value: two decimals, trailing zeros dropped.
#[must_use]
pub fn compact(value: f64) -> String {
    let text = format!("{value:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// A float as a decimal that reads back as a float (`1.0`, not `1`).
#[must_use]
pub fn decimal(value: f64) -> String {
    let text = value.to_string();
    if text.contains('.') {
        text
    } else {
        format!("{text}.0")
    }
}

/// What one theme build keeps while it draws.
pub struct Canvas {
    /// Theme colour name (`accent1`) to `RRGGBB`.
    pub scheme: HashMap<String, String>,
    /// Slide colour role (`bg1`, `tx1`...) to theme colour name.
    pub clrmap: HashMap<String, String>,
    /// Slide width in EMU.
    pub width: i64,
    /// Slide height in EMU.
    pub height: i64,
    /// Stage pixels per EMU.
    pub scale: f64,
    /// The gradient definitions made for the SVG being drawn.
    pub defs: Vec<String>,
    /// Constructs drawn as a rectangle or not at all, counted by kind.
    pub stats: BTreeMap<String, u32>,
    gradients: u32,
    media: Option<(Package, Vec<Rel>)>,
}

impl Canvas {
    /// A canvas for a slide of `width` x `height` EMU with these colour tables.
    #[must_use]
    pub fn new(
        scheme: HashMap<String, String>,
        clrmap: HashMap<String, String>,
        width: i64,
        height: i64,
    ) -> Canvas {
        Canvas {
            scheme,
            clrmap,
            width,
            height,
            scale: f64::from(STAGE_W) / float(width),
            defs: Vec::new(),
            stats: BTreeMap::new(),
            gradients: 0,
            media: None,
        }
    }

    /// Hands the package pictures are read from.
    pub fn attach(&mut self, package: Package) {
        self.media = Some((package, Vec::new()));
    }

    /// Resolves pictures against the relationships of the part `name` from now on.
    ///
    /// # Errors
    /// The part's relationships are not well-formed.
    pub fn enter(&mut self, name: &str) -> Result<(), Error> {
        if let Some((package, rels)) = &mut self.media {
            *rels = package.rels(name)?;
        }
        Ok(())
    }

    /// The `data:` URI of the picture the relationship `id` of the current part points at.
    ///
    /// # Errors
    /// There is no such relationship or part.
    pub fn picture(&mut self, id: &str) -> Result<String, Error> {
        use base64::Engine as _;
        let Some((package, rels)) = &mut self.media else {
            return Err(Error::Internal(
                "a picture is drawn without a package".into(),
            ));
        };
        let rel = rels.iter().find(|rel| rel.id == id).ok_or_else(|| {
            Error::refused(
                format!("a picture names the missing relationship {id}"),
                400,
            )
        })?;
        let bytes = package.read(&rel.target)?;
        let kind = package.content_type(&rel.target);
        let body = base64::engine::general_purpose::STANDARD.encode(bytes);
        Ok(format!("data:{kind};base64,{body}"))
    }
}

/// (hue, lightness, saturation) of an RGB colour on 0..1, as Python's `colorsys.rgb_to_hls`.
fn rgb_to_hls(r: f64, g: f64, b: f64) -> (f64, f64, f64) {
    let (high, low) = (r.max(g).max(b), r.min(g).min(b));
    let (sum, range) = (high + low, high - low);
    let lightness = sum / 2.0;
    if range <= 0.0 {
        return (0.0, lightness, 0.0);
    }
    let saturation = if lightness <= 0.5 {
        range / sum
    } else {
        range / (2.0 - high - low)
    };
    let (rc, gc, bc) = ((high - r) / range, (high - g) / range, (high - b) / range);
    let hue = if r >= g && r >= b {
        bc - gc
    } else if g >= b {
        2.0 + rc - bc
    } else {
        4.0 + gc - rc
    };
    ((hue / 6.0).rem_euclid(1.0), lightness, saturation)
}

/// One channel of `hls_to_rgb`.
fn channel(m1: f64, m2: f64, hue: f64) -> f64 {
    let hue = hue.rem_euclid(1.0);
    if hue < 1.0 / 6.0 {
        m1 + (m2 - m1) * hue * 6.0
    } else if hue < 0.5 {
        m2
    } else if hue < 2.0 / 3.0 {
        m1 + (m2 - m1) * (2.0 / 3.0 - hue) * 6.0
    } else {
        m1
    }
}

/// (r, g, b) on 0..1 of a hue, lightness and saturation, as Python's `colorsys.hls_to_rgb`.
fn hls_to_rgb(h: f64, l: f64, s: f64) -> (f64, f64, f64) {
    if s == 0.0 {
        return (l, l, l);
    }
    let m2 = if l <= 0.5 {
        l * (1.0 + s)
    } else {
        l + s - l * s
    };
    let m1 = 2.0 * l - m2;
    (
        channel(m1, m2, h + 1.0 / 3.0),
        channel(m1, m2, h),
        channel(m1, m2, h - 1.0 / 3.0),
    )
}

/// (r, g, b) on 0..255 of an `hslClr` or `scrgbClr`, which OOXML writes in 1/100000 units.
fn unit_colour(node: &Node) -> Result<[f64; 3], Error> {
    let unit = |name: &str| -> Result<f64, Error> {
        Ok((float(num(node, name)?) / 100_000.0).clamp(0.0, 1.0))
    };
    let channels = if node.name == "hslClr" {
        // the hue is counted in 1/60000 of a degree
        let hue = (float(num(node, "hue")?) / 60_000.0 / 360.0).rem_euclid(1.0);
        let (r, g, b) = hls_to_rgb(hue, unit("lum")?, unit("sat")?);
        [r, g, b]
    } else {
        // scrgbClr is linear light: apply the sRGB transfer curve
        let curve = |x: f64| {
            if x <= 0.003_130_8 {
                12.92 * x
            } else {
                1.055 * x.powf(1.0 / 2.4) - 0.055
            }
        };
        [curve(unit("r")?), curve(unit("g")?), curve(unit("b")?)]
    };
    Ok(channels.map(|x| 255.0 * x))
}

/// True for six hexadecimal digits.
fn is_hex6(text: &str) -> bool {
    text.len() == 6 && text.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The `RRGGBB` a colour element names before its transforms; a malformed value is black.
fn base_hex(canvas: &Canvas, node: &Node) -> Result<String, Error> {
    let val = node.attr("val");
    let hex = match node.name.as_str() {
        "hslClr" | "scrgbClr" => hex_color(unit_colour(node)?)[1..].to_owned(),
        "sysClr" => node
            .attr("lastClr")
            .filter(|v| !v.is_empty())
            .unwrap_or("000000")
            .to_owned(),
        "schemeClr" => {
            let name = val.unwrap_or_default();
            let slot = canvas.clrmap.get(name).map_or(name, String::as_str);
            canvas
                .scheme
                .get(slot)
                .map_or("000000", String::as_str)
                .to_owned()
        }
        "prstClr" => if val == Some("white") {
            "FFFFFF"
        } else {
            "000000"
        }
        .to_owned(),
        _ => val.unwrap_or_default().to_owned(),
    };
    // a malformed or hostile value is drawn black
    Ok(if is_hex6(&hex) {
        hex
    } else {
        "000000".to_owned()
    })
}

/// `rgb` (0..255) with its lightness or saturation changed by the transform `name` and `amount`.
fn in_hls(rgb: [f64; 3], name: &str, amount: f64) -> [f64; 3] {
    let (hue, light, sat) = rgb_to_hls(rgb[0] / 255.0, rgb[1] / 255.0, rgb[2] / 255.0);
    let light = match name {
        "lumMod" => light * amount,
        "lumOff" => (light + amount).min(1.0),
        _ => light,
    };
    let sat = if name == "satMod" {
        (sat * amount).min(1.0)
    } else {
        sat
    };
    let (r, g, b) = hls_to_rgb(hue, light, sat);
    [r * 255.0, g * 255.0, b * 255.0]
}

/// (`#RRGGBB`, alpha) of a colour element with its transforms applied.
///
/// # Errors
/// A transform's value is not a whole number.
pub fn color_of(canvas: &Canvas, node: &Node) -> Result<(String, f64), Error> {
    let hex = base_hex(canvas, node)?;
    let byte = |at: usize| f64::from(u8::from_str_radix(&hex[at..at + 2], 16).unwrap_or(0));
    let mut rgb = [byte(0), byte(2), byte(4)];
    let mut alpha = 1.0;
    for transform in &node.kids {
        let amount = float(num(transform, "val")?) / 100_000.0;
        match transform.name.as_str() {
            name @ ("lumMod" | "lumOff" | "satMod") => rgb = in_hls(rgb, name, amount),
            "tint" => rgb = rgb.map(|v| v * amount + 255.0 * (1.0 - amount)),
            "shade" => rgb = rgb.map(|v| v * amount),
            "alpha" => alpha = amount,
            "alphaMod" => alpha *= amount,
            _ => {}
        }
    }
    Ok((hex_color(rgb), alpha))
}

/// The first colour child of `parent`, if any.
///
/// # Errors
/// As `color_of`.
pub fn color(canvas: &Canvas, parent: &Node) -> Result<Option<(String, f64)>, Error> {
    parent
        .kids
        .iter()
        .find(|kid| COLOURS.contains(&kid.name.as_str()))
        .map(|kid| color_of(canvas, kid))
        .transpose()
}

/// The first colour at any depth below `node` (gradient lines are drawn solid).
///
/// # Errors
/// As `color_of`.
pub fn first_color(canvas: &Canvas, node: &Node) -> Result<Option<(String, f64)>, Error> {
    node.descendants()
        .into_iter()
        .find(|kid| COLOURS.contains(&kid.name.as_str()))
        .map(|kid| color_of(canvas, kid))
        .transpose()
}

/// An SVG fill or stroke attribute (with its opacity) for a colour, or `none`.
#[must_use]
pub fn paint(attr: &str, colour: Option<&(String, f64)>) -> String {
    match colour {
        None => format!("{attr}=\"none\""),
        Some((hex, alpha)) if *alpha < 1.0 => {
            format!("{attr}=\"{hex}\" {attr}-opacity=\"{}\"", compact(*alpha))
        }
        Some((hex, _)) => format!("{attr}=\"{hex}\""),
    }
}

/// A percentage written as `50%` or in OOXML's 1/100000 units, as a fraction.
fn fraction(value: &str) -> Result<f64, Error> {
    let bad = || Error::refused(format!("not a percentage: {value:?}"), 400);
    match value.strip_suffix('%') {
        Some(percent) => Ok(percent.trim().parse::<f64>().map_err(|_| bad())? / 100.0),
        None => Ok(float(value.trim().parse::<i64>().map_err(|_| bad())?) / 100_000.0),
    }
}

/// Defines the gradient of a `gradFill` in `canvas.defs` and returns its id.
///
/// A linear gradient takes its angle from `lin`; a radial one its centre from `fillToRect` and a
/// radius that reaches the far corner.
///
/// # Errors
/// A stop or an angle is not a number.
pub fn gradient(canvas: &mut Canvas, node: &Node) -> Result<String, Error> {
    canvas.gradients += 1;
    let id = format!("g{}", canvas.gradients);
    let mut stops = String::new();
    for stop in node.child("gsLst").map_or(&[][..], |list| &list.kids[..]) {
        // a valid file has a colour in every stop; a malformed stop is black, as `color_of` does
        let (hex, alpha) = color(canvas, stop)?.unwrap_or(("#000000".to_owned(), 1.0));
        let offset = compact(float(required_num(stop, "pos")?) / 100_000.0);
        let opacity = if alpha < 1.0 {
            format!(" stop-opacity=\"{}\"", compact(alpha))
        } else {
            String::new()
        };
        let _ = write!(
            stops,
            "<stop offset=\"{offset}\" stop-color=\"{hex}\"{opacity}/>"
        );
    }
    let definition = if let Some(path) = node.child("path") {
        let edge = |name: &str| -> Result<f64, Error> {
            path.child("fillToRect")
                .map_or(Ok(0.5), |rect| rect.attr(name).map_or(Ok(0.0), fraction))
        };
        let (left, top, right, bottom) = (edge("l")?, edge("t")?, edge("r")?, edge("b")?);
        let (cx, cy) = (
            left + (1.0 - left - right) / 2.0,
            top + (1.0 - top - bottom) / 2.0,
        );
        let radius = f64::hypot(cx.max(1.0 - cx), cy.max(1.0 - cy));
        format!(
            "<radialGradient id=\"{id}\" cx=\"{}\" cy=\"{}\" r=\"{}\">{stops}</radialGradient>",
            compact(cx),
            compact(cy),
            compact(radius)
        )
    } else {
        let angle = match node.child("lin") {
            Some(lin) => (float(num(lin, "ang")?) / 60_000.0).to_radians(),
            None => 0.0,
        };
        let (dx, dy) = (angle.cos() / 2.0, angle.sin() / 2.0);
        format!(
            "<linearGradient id=\"{id}\" x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\">{stops}\
             </linearGradient>",
            compact(0.5 - dx),
            compact(0.5 - dy),
            compact(0.5 + dx),
            compact(0.5 + dy)
        )
    };
    canvas.defs.push(definition);
    Ok(id)
}

/// The SVG fill attribute of a shape-properties node; pattern and picture fills cannot be drawn
/// and are only counted.
///
/// # Errors
/// A colour or gradient of the fill is malformed.
pub fn fill(canvas: &mut Canvas, props: &Node) -> Result<String, Error> {
    for kid in &props.kids {
        match kid.name.as_str() {
            "solidFill" => return Ok(paint("fill", color(canvas, kid)?.as_ref())),
            "gradFill" => return Ok(format!("fill=\"url(#{})\"", gradient(canvas, kid)?)),
            "blipFill" | "pattFill" => *canvas.stats.entry(kid.name.clone()).or_default() += 1,
            _ => {}
        }
    }
    Ok("fill=\"none\"".to_owned())
}

/// The SVG stroke attributes of a shape's outline: colour, width (EMU), dash, joins and caps.
///
/// # Errors
/// A colour or the width is malformed.
pub fn stroke(canvas: &mut Canvas, props: &Node) -> Result<String, Error> {
    let Some(line) = props.child("ln") else {
        return Ok("stroke=\"none\"".to_owned());
    };
    let mut colour = None;
    for kid in &line.kids {
        match kid.name.as_str() {
            "solidFill" => colour = color(canvas, kid)?,
            "gradFill" => {
                *canvas.stats.entry("line gradFill".to_owned()).or_default() += 1;
                colour = first_color(canvas, kid)?;
            }
            _ => {}
        }
    }
    let Some(colour) = colour else {
        return Ok("stroke=\"none\"".to_owned());
    };
    let width = match num(line, "w")? {
        0 => 9525,
        w => w,
    };
    let mut out = format!(
        "{} stroke-width=\"{width}\"",
        paint("stroke", Some(&colour))
    );
    let dash = line
        .child("prstDash")
        .and_then(|d| DASHES.iter().find(|(name, _)| Some(*name) == d.attr("val")));
    if let Some((_, pattern)) = dash {
        let lengths: Vec<String> = pattern
            .split(' ')
            .map(|part| compact(part.parse::<f64>().unwrap_or(0.0) * float(width)))
            .collect();
        let _ = write!(out, " stroke-dasharray=\"{}\"", lengths.join(" "));
    }
    for join in ["round", "bevel", "miter"] {
        if line.child(join).is_some() {
            let _ = write!(out, " stroke-linejoin=\"{join}\"");
        }
    }
    if line.attr("cap") == Some("rnd") {
        out.push_str(" stroke-linecap=\"round\"");
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap is the test's failure")]

    use super::*;

    const NSDECL: &str = r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main""#;

    fn canvas() -> Canvas {
        let scheme = [
            ("lt1", "FFFFFF"),
            ("dk1", "000000"),
            ("accent1", "FF0000"),
            ("accent2", "0000FF"),
        ];
        Canvas::new(
            scheme
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
            [("bg1", "lt1"), ("tx1", "dk1")]
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
            9_144_000,
            5_143_500,
        )
    }

    fn col(canvas: &Canvas, inner: &str) -> (String, f64) {
        let xml = format!("<a:solidFill {NSDECL}>{inner}</a:solidFill>");
        color(canvas, &Node::parse(xml.as_bytes(), "t").unwrap())
            .unwrap()
            .unwrap()
    }

    #[test]
    fn colour_transforms_hand_computed() {
        let c = canvas();
        let want = |hex: &str, alpha: f64| (hex.to_owned(), alpha);
        assert_eq!(
            col(
                &c,
                r#"<a:schemeClr val="accent1"><a:lumMod val="50000"/></a:schemeClr>"#
            ),
            want("#800000", 1.0)
        );
        assert_eq!(
            col(
                &c,
                concat!(
                    r#"<a:schemeClr val="accent2">"#,
                    r#"<a:lumMod val="50000"/><a:lumOff val="50000"/></a:schemeClr>"#
                )
            ),
            want("#8080FF", 1.0)
        );
        // through the clrMap
        assert_eq!(col(&c, r#"<a:schemeClr val="bg1"/>"#), want("#FFFFFF", 1.0));
        assert_eq!(
            col(
                &c,
                r#"<a:schemeClr val="tx1"><a:tint val="50000"/></a:schemeClr>"#
            ),
            want("#808080", 1.0)
        );
        assert_eq!(
            col(
                &c,
                r#"<a:srgbClr val="FFFFFF"><a:shade val="50000"/></a:srgbClr>"#
            ),
            want("#808080", 1.0)
        );
        assert_eq!(
            col(
                &c,
                r#"<a:srgbClr val="102030"><a:alpha val="25000"/></a:srgbClr>"#
            ),
            want("#102030", 0.25)
        );
    }

    #[test]
    fn hsl_and_scrgb_colours_hand_computed() {
        let c = canvas();
        let want = |hex: &str, alpha: f64| (hex.to_owned(), alpha);
        // hue 0 and 120 degrees (in 1/60000 degree), full saturation, half lightness: red, green
        assert_eq!(
            col(&c, r#"<a:hslClr hue="0" sat="100000" lum="50000"/>"#),
            want("#FF0000", 1.0)
        );
        assert_eq!(
            col(&c, r#"<a:hslClr hue="7200000" sat="100000" lum="50000"/>"#),
            want("#00FF00", 1.0)
        );
        // linear 0.18 through the sRGB curve: 255 * (1.055 * 0.18 ** (1 / 2.4) - 0.055) = 117.6
        assert_eq!(
            col(&c, r#"<a:scrgbClr r="18000" g="18000" b="18000"/>"#),
            want("#767676", 1.0)
        );
        assert_eq!(
            col(
                &c,
                r#"<a:scrgbClr r="100000" g="0" b="0"><a:alpha val="50000"/></a:scrgbClr>"#
            ),
            want("#FF0000", 0.5)
        );
    }

    #[test]
    fn a_gradient_stop_without_a_colour_is_drawn_black() {
        let mut c = canvas();
        let xml = format!(
            r#"<a:gradFill {NSDECL}><a:gsLst><a:gs pos="0"/>
               <a:gs pos="100000"><a:srgbClr val="FFFFFF"/></a:gs></a:gsLst></a:gradFill>"#
        );
        gradient(&mut c, &Node::parse(xml.as_bytes(), "t").unwrap()).unwrap();
        assert!(c.defs[0].contains(r##"offset="0" stop-color="#000000""##));
        assert!(c.defs[0].contains(r##"stop-color="#FFFFFF""##));
    }

    #[test]
    fn numbers_are_written_compactly() {
        assert_eq!(compact(2.0), "2");
        assert_eq!(compact(0.5), "0.5");
        assert_eq!(compact(12.345), "12.35");
        assert_eq!(decimal(1.0), "1.0");
        assert_eq!(decimal(0.25), "0.25");
    }
}
