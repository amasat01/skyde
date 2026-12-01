//! The non-placeholder shapes of a master or layout drawn as SVG: preset and custom geometry,
//! pictures and groups, each placed by its transform.

use std::collections::HashMap;
use std::fmt::Write as _;

use skyde_service::Error;

use super::boxes::name_of;
use super::paint::{Canvas, compact, fill, float, num, required_num, stroke};
use super::xml::Node;

/// A shape's position, size and orientation read from an `a:xfrm`.
struct Frame {
    x: i64,
    y: i64,
    w: i64,
    h: i64,
    rotation: f64,
    flip_x: i64,
    flip_y: i64,
}

impl Frame {
    /// The frame of `xfrm`; zeros and no flip when the node is absent.
    fn of(xfrm: Option<&Node>) -> Result<Frame, Error> {
        let Some(xfrm) = xfrm else {
            return Ok(Frame {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
                rotation: 0.0,
                flip_x: 1,
                flip_y: 1,
            });
        };
        let missing = |what: &str| Error::refused(format!("a transform without {what}"), 400);
        let off = xfrm.child("off").ok_or_else(|| missing("a:off"))?;
        let ext = xfrm.child("ext").ok_or_else(|| missing("a:ext"))?;
        Ok(Frame {
            x: required_num(off, "x")?,
            y: required_num(off, "y")?,
            w: required_num(ext, "cx")?,
            h: required_num(ext, "cy")?,
            rotation: float(num(xfrm, "rot")?) / 60_000.0,
            flip_x: if xfrm.attr("flipH") == Some("1") {
                -1
            } else {
                1
            },
            flip_y: if xfrm.attr("flipV") == Some("1") {
                -1
            } else {
                1
            },
        })
    }

    /// The SVG transform that places a shape drawn at the origin: rotation and flips about the
    /// frame's centre, then the frame's corner.
    fn transform(&self) -> String {
        format!("{} translate({} {})", self.about_centre(), self.x, self.y)
    }

    /// The SVG transform that rotates and flips around the frame's centre.
    fn about_centre(&self) -> String {
        let (cx, cy) = (
            float(self.x) + float(self.w) / 2.0,
            float(self.y) + float(self.h) / 2.0,
        );
        format!(
            "translate({} {}) rotate({}) scale({} {}) translate({} {})",
            compact(cx),
            compact(cy),
            compact(self.rotation),
            self.flip_x,
            self.flip_y,
            compact(-cx),
            compact(-cy)
        )
    }
}

/// (SVG tag, attributes) of a plain `w` x `h` rectangle, also drawn for unsupported presets.
fn rect(w: f64, h: f64) -> (&'static str, String) {
    (
        "rect",
        format!("width=\"{}\" height=\"{}\"", compact(w), compact(h)),
    )
}

/// The points of the polygon presets, from the shape size and its adjust values.
fn polygon_points(
    prst: &str,
    w: f64,
    h: f64,
    adjust: &HashMap<String, i64>,
) -> Option<Vec<(f64, f64)>> {
    let side = w.min(h);
    let a = |name: &str, default: i64| float(adjust.get(name).copied().unwrap_or(default));
    Some(match prst {
        "triangle" => vec![(w * a("adj", 50_000) / 100_000.0, 0.0), (w, h), (0.0, h)],
        "hexagon" => {
            let x1 = side * a("adj", 25_000).min(50_000.0 * w / side) / 100_000.0;
            let dy = h / 2.0 * a("vf", 115_470) / 100_000.0 * (std::f64::consts::PI / 3.0).sin();
            vec![
                (0.0, h / 2.0),
                (x1, h / 2.0 - dy),
                (w - x1, h / 2.0 - dy),
                (w, h / 2.0),
                (w - x1, h / 2.0 + dy),
                (x1, h / 2.0 + dy),
            ]
        }
        "parallelogram" => {
            let x1 = side * a("adj", 25_000).min(100_000.0 * w / side) / 100_000.0;
            vec![(x1, 0.0), (w, 0.0), (w - x1, h), (0.0, h)]
        }
        "chevron" => {
            let x1 = side * a("adj", 50_000).min(100_000.0 * w / side) / 100_000.0;
            vec![
                (0.0, 0.0),
                (w - x1, 0.0),
                (w, h / 2.0),
                (w - x1, h),
                (0.0, h),
                (x1, h / 2.0),
            ]
        }
        _ => return None,
    })
}

/// (SVG tag, attributes) of a preset geometry of size `w` x `h` with adjust values `adjust`.
///
/// The presets are rect, roundRect, ellipse, line, triangle, hexagon, parallelogram and chevron;
/// `None` when the preset is not supported.
fn preset(
    prst: &str,
    w: f64,
    h: f64,
    adjust: &HashMap<String, i64>,
) -> Result<Option<(&'static str, String)>, Error> {
    let a = |name: &str, default: i64| float(adjust.get(name).copied().unwrap_or(default));
    Ok(Some(match prst {
        "rect" => rect(w, h),
        "roundRect" => {
            let r = compact(w.min(h) * a("adj", 16_667).min(50_000.0) / 100_000.0);
            (
                "rect",
                format!(
                    "width=\"{}\" height=\"{}\" rx=\"{r}\" ry=\"{r}\"",
                    compact(w),
                    compact(h)
                ),
            )
        }
        "ellipse" => (
            "ellipse",
            format!(
                "cx=\"{}\" cy=\"{}\" rx=\"{}\" ry=\"{}\"",
                compact(w / 2.0),
                compact(h / 2.0),
                compact(w / 2.0),
                compact(h / 2.0)
            ),
        ),
        "line" | "straightConnector1" => (
            "line",
            format!(
                "x1=\"0\" y1=\"0\" x2=\"{}\" y2=\"{}\"",
                compact(w),
                compact(h)
            ),
        ),
        _ => {
            if w.min(h) <= 0.0 && matches!(prst, "hexagon" | "parallelogram" | "chevron") {
                return Err(Error::refused(
                    format!("a {prst} shape without a size"),
                    400,
                ));
            }
            let Some(points) = polygon_points(prst, w, h, adjust) else {
                return Ok(None);
            };
            let list: Vec<String> = points
                .iter()
                .map(|(x, y)| format!("{},{}", compact(*x), compact(*y)))
                .collect();
            ("polygon", format!("points=\"{}\"", list.join(" ")))
        }
    }))
}

/// `[(d, fill?, stroke?)]` of a `custGeom`, scaled from each path's own size to the shape's.
fn custom_paths(geometry: &Node, w: i64, h: i64) -> Result<Vec<(String, bool, bool)>, Error> {
    let mut out = Vec::new();
    for path in geometry
        .descendants()
        .into_iter()
        .filter(|n| n.name == "path")
    {
        // a path scales from its own w/h to the shape's extents; without its own it is 1:1
        let own = |name: &str, shape: i64| -> Result<f64, Error> {
            let size = match num(path, name)? {
                0 if shape == 0 => 1,
                0 => shape,
                size => size,
            };
            Ok(float(shape) / float(size))
        };
        let (sx, sy) = (own("w", w)?, own("h", h)?);
        let mut d = String::new();
        let mut cursor = (0.0, 0.0);
        for command in &path.kids {
            let mut points = Vec::new();
            for pt in command.children("pt") {
                points.push((
                    float(required_num(pt, "x")?) * sx,
                    float(required_num(pt, "y")?) * sy,
                ));
            }
            let letter = match command.name.as_str() {
                "moveTo" => "M",
                "lnTo" => "L",
                "cubicBezTo" => "C",
                "quadBezTo" => "Q",
                "close" => {
                    d.push('Z');
                    continue;
                }
                "arcTo" => {
                    let (wr, hr) = (
                        float(required_num(command, "wR")?) * sx,
                        float(required_num(command, "hR")?) * sy,
                    );
                    let start = (float(required_num(command, "stAng")?) / 60_000.0).to_radians();
                    let sweep = (float(required_num(command, "swAng")?) / 60_000.0).to_radians();
                    let end = (
                        cursor.0 - wr * start.cos() + wr * (start + sweep).cos(),
                        cursor.1 - hr * start.sin() + hr * (start + sweep).sin(),
                    );
                    let _ = write!(
                        d,
                        "A{} {} 0 {} {} {} {}",
                        compact(wr),
                        compact(hr),
                        i32::from(sweep.abs() > std::f64::consts::PI),
                        i32::from(sweep > 0.0),
                        compact(end.0),
                        compact(end.1)
                    );
                    cursor = end;
                    continue;
                }
                _ => continue,
            };
            let list: Vec<String> = points
                .iter()
                .map(|(x, y)| format!("{} {}", compact(*x), compact(*y)))
                .collect();
            d.push_str(letter);
            d.push_str(&list.join(" "));
            if let Some(last) = points.last() {
                cursor = *last;
            }
        }
        out.push((
            d,
            path.attr("fill") != Some("none"),
            path.attr("stroke") != Some("0"),
        ));
    }
    Ok(out)
}

/// Keeps or blanks each half of a combined `fill=... stroke=...` string by the path's own flags.
fn select(paint: &str, fills: bool, strokes: bool) -> String {
    let (fill_part, stroke_part) = paint.split_once(" stroke=").unwrap_or((paint, ""));
    let fill_part = if fills { fill_part } else { "fill=\"none\"" };
    if !stroke_part.is_empty() && strokes {
        format!("{fill_part} stroke={stroke_part}")
    } else {
        format!("{fill_part} stroke=\"none\"")
    }
}

/// `&`, `<`, `>` and both quotes escaped as `html.escape(quote=True)` does.
fn html_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#x27;")
}

/// The whole of a picture's width or height in the units of `a:srcRect` (hundred-thousandths).
const CROP_WHOLE: i64 = 100_000;

/// The crop of a picture, `[left, top, right, bottom]` in hundred-thousandths of the picture's
/// size (ECMA-376 20.1.8.55; a negative value extends the picture); `None` when the picture is
/// not cropped.
fn crop_of(pic: &Node) -> Result<Option<[i64; 4]>, Error> {
    let Some(rect) = pic.at("blipFill/srcRect") else {
        return Ok(None);
    };
    let crop = [
        num(rect, "l")?,
        num(rect, "t")?,
        num(rect, "r")?,
        num(rect, "b")?,
    ];
    Ok((crop != [0; 4]).then_some(crop))
}

/// A crop amount as the fraction of the picture it is, to its five decimals.
fn fraction(amount: i64) -> String {
    let text = format!("{:.5}", float(amount) / float(CROP_WHOLE));
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// A top-level picture of a master or layout: what the page needs to draw it as a piece of its own.
pub struct Picture {
    /// The picture's shape name, spaces written `-`: the member name a deck's template key uses.
    pub key: String,
    /// Left, top, width and height in EMU.
    pub frame: [i64; 4],
    /// The image as a `data:` URI.
    pub href: String,
    /// The crop `[left, top, right, bottom]` in hundred-thousandths, when the picture is cropped.
    pub crop: Option<[i64; 4]>,
}

impl Picture {
    /// The crop as fractions of the picture, `[left, top, right, bottom]`.
    #[must_use]
    pub fn crop_fractions(&self) -> Option<[f64; 4]> {
        self.crop
            .map(|crop| crop.map(|amount| float(amount) / float(CROP_WHOLE)))
    }
}

/// The member name of a shape name: spaces written `-`.
pub(crate) fn key_of(name: &str) -> String {
    name.replace(' ', "-")
}

/// True for a top-level picture the page can place as a piece: not a placeholder, sized, and
/// neither rotated nor flipped (the page places a frame only).
fn is_piece(element: &Node) -> Result<bool, Error> {
    if element.name != "pic" || is_placeholder(element) {
        return Ok(false);
    }
    let frame = Frame::of(element.at("spPr/xfrm"))?;
    Ok(frame.w > 0
        && frame.h > 0
        && frame.rotation == 0.0
        && frame.flip_x == 1
        && frame.flip_y == 1)
}

/// The shape names (member form) of the top-level pictures of `tree` that the page can place.
///
/// # Errors
/// A transform's numbers are malformed.
pub(crate) fn piece_keys(tree: &Node) -> Result<Vec<String>, Error> {
    let mut keys = Vec::new();
    for element in &tree.kids {
        if is_piece(element)? {
            keys.push(key_of(name_of(element)));
        }
    }
    Ok(keys)
}

/// Reads a `pic` element: its name, frame, image and crop.
fn read_picture(canvas: &mut Canvas, element: &Node) -> Result<Picture, Error> {
    let props = element.child("spPr").ok_or_else(|| {
        Error::refused(format!("a {} without shape properties", element.name), 400)
    })?;
    let frame = Frame::of(props.child("xfrm"))?;
    let blip = element
        .at("blipFill/blip")
        .ok_or_else(|| Error::refused("a picture without a blip", 400))?;
    // a picture saved as SVG alone (no raster fallback) names its part on the blip's SVG
    // extension instead of on the blip
    let id = blip
        .attr("r:embed")
        .or_else(|| {
            blip.descendant("svgBlip")
                .and_then(|svg| svg.attr("r:embed"))
        })
        .unwrap_or_default();
    Ok(Picture {
        key: key_of(name_of(element)),
        frame: [frame.x, frame.y, frame.w, frame.h],
        href: canvas.picture(id)?,
        crop: crop_of(element)?,
    })
}

/// A picture as SVG: the frame placed by its transform, cropped to its window when it has a crop.
fn picture_svg(picture: &Picture, transform: &str) -> String {
    let [_, _, width, height] = picture.frame;
    let href = &picture.href;
    let body = match picture.crop {
        None => format!(
            "<image href=\"{href}\" width=\"{width}\" height=\"{height}\" \
             preserveAspectRatio=\"none\"/>"
        ),
        // the frame shows the cropped window of the picture, stretched to the frame: the
        // window is the nested viewport's viewBox over the picture drawn as one unit square
        Some([left, top, right, bottom]) => format!(
            "<svg width=\"{width}\" height=\"{height}\" viewBox=\"{} {} {} {}\" \
             preserveAspectRatio=\"none\"><image href=\"{href}\" width=\"1\" height=\"1\" \
             preserveAspectRatio=\"none\"/></svg>",
            fraction(left),
            fraction(top),
            fraction(CROP_WHOLE - left - right),
            fraction(CROP_WHOLE - top - bottom),
        ),
    };
    format!("<g data-s=\"1\" transform=\"{transform}\">{body}</g>")
}

/// One non-placeholder shape (`sp`, `cxnSp`, `pic`) as `<g data-s>`.
fn leaf(canvas: &mut Canvas, element: &Node) -> Result<String, Error> {
    let props = element.child("spPr").ok_or_else(|| {
        Error::refused(format!("a {} without shape properties", element.name), 400)
    })?;
    let frame = Frame::of(props.child("xfrm"))?;
    let transform = frame.transform();
    if element.name == "pic" {
        return Ok(picture_svg(&read_picture(canvas, element)?, &transform));
    }
    let paint = format!("{} {}", fill(canvas, props)?, stroke(canvas, props)?);
    let body = if let Some(geometry) = props.child("custGeom") {
        let mut body = String::new();
        for (d, fills, strokes) in custom_paths(geometry, frame.w, frame.h)? {
            let _ = write!(body, "<path d=\"{d}\" {}/>", select(&paint, fills, strokes));
        }
        body
    } else {
        let geometry = props.child("prstGeom");
        let prst = geometry.and_then(|g| g.attr("prst")).unwrap_or("rect");
        let mut adjust = HashMap::new();
        for guide in geometry
            .map_or_else(Vec::new, Node::descendants)
            .into_iter()
            .filter(|n| n.name == "gd")
        {
            let value = guide
                .attr("fmla")
                .and_then(|f| f.split_whitespace().nth(1))
                .and_then(|v| v.parse().ok());
            if let (Some(name), Some(value)) = (guide.attr("name"), value) {
                adjust.insert(name.to_owned(), value);
            }
        }
        let (w, h) = (float(frame.w), float(frame.h));
        let mut body = String::new();
        let shape = if let Some(shape) = preset(prst, w, h, &adjust)? {
            shape
        } else {
            *canvas.stats.entry(prst.to_owned()).or_default() += 1;
            body = format!(
                "<!-- unsupported prst: {} -->",
                html_escape(prst).replace("--", "")
            );
            rect(w, h)
        };
        let _ = write!(body, "<{} {} {paint}/>", shape.0, shape.1);
        body
    };
    Ok(format!(
        "<g data-s=\"1\" transform=\"{transform}\">{body}</g>"
    ))
}

/// True when a child of `element` is a placeholder's non-visual properties.
fn is_placeholder(element: &Node) -> bool {
    element.kids.iter().any(|kid| kid.at("nvPr/ph").is_some())
}

/// The SVG for every non-placeholder shape of a shape tree, groups recursed with their child
/// coordinate transform. Placeholders become text boxes, not artwork.
///
/// # Errors
/// A shape's numbers or picture are malformed.
fn walk(canvas: &mut Canvas, tree: &Node) -> Result<String, Error> {
    let mut out = String::new();
    for element in &tree.kids {
        match element.name.as_str() {
            "sp" | "cxnSp" | "pic" if !is_placeholder(element) => {
                out.push_str(&leaf(canvas, element)?);
            }
            "grpSp" => out.push_str(&group(canvas, element)?),
            _ => {}
        }
    }
    Ok(out)
}

/// A shape tree's artwork drawn once: as a whole, without its placeable top-level pictures, and
/// those pictures by themselves.
pub struct Artwork {
    /// Every shape in drawing order, as `walk` draws it.
    pub whole: String,
    /// The shapes but the top-level pictures in `pictures`; the page draws those as pieces.
    pub without_pictures: String,
    /// The top-level pictures the page can place, in drawing order.
    pub pictures: Vec<Picture>,
}

/// The artwork of a shape tree (see `Artwork`); pictures inside groups stay in the drawing.
///
/// # Errors
/// A shape's numbers or picture are malformed.
pub fn artwork(canvas: &mut Canvas, tree: &Node) -> Result<Artwork, Error> {
    let mut art = Artwork {
        whole: String::new(),
        without_pictures: String::new(),
        pictures: Vec::new(),
    };
    for element in &tree.kids {
        if is_piece(element)? {
            let picture = read_picture(canvas, element)?;
            let frame = Frame::of(element.at("spPr/xfrm"))?;
            art.whole
                .push_str(&picture_svg(&picture, &frame.transform()));
            art.pictures.push(picture);
            continue;
        }
        let drawn = match element.name.as_str() {
            "sp" | "cxnSp" | "pic" if !is_placeholder(element) => leaf(canvas, element)?,
            "grpSp" => group(canvas, element)?,
            _ => continue,
        };
        art.whole.push_str(&drawn);
        art.without_pictures.push_str(&drawn);
    }
    Ok(art)
}

/// The frames `[x, y, width, height]` in EMU of the artwork of a shape tree: each non-placeholder
/// shape and each group by its own frame, rotation ignored; shapes without a size are left out.
///
/// # Errors
/// A transform's numbers are malformed.
pub fn extents(tree: &Node) -> Result<Vec<[i64; 4]>, Error> {
    let mut frames = Vec::new();
    for element in &tree.kids {
        let xfrm = match element.name.as_str() {
            "sp" | "cxnSp" | "pic" if !is_placeholder(element) => element.at("spPr/xfrm"),
            "grpSp" => element.at("grpSpPr/xfrm"),
            _ => None,
        };
        let frame = Frame::of(xfrm)?;
        if frame.w > 0 && frame.h > 0 {
            frames.push([frame.x, frame.y, frame.w, frame.h]);
        }
    }
    Ok(frames)
}

/// A group as a `<g>` that maps its child coordinates onto its own frame.
fn group(canvas: &mut Canvas, element: &Node) -> Result<String, Error> {
    let xfrm = element.at("grpSpPr/xfrm");
    let frame = Frame::of(xfrm)?;
    let (child_off, child_ext) = (
        xfrm.and_then(|x| x.child("chOff")),
        xfrm.and_then(|x| x.child("chExt")),
    );
    let (cx0, cy0) = match child_off {
        Some(o) => (required_num(o, "x")?, required_num(o, "y")?),
        None => (0, 0),
    };
    let (cw, ch) = match child_ext {
        Some(e) => (required_num(e, "cx")?, required_num(e, "cy")?),
        None => (frame.w, frame.h),
    };
    let ratio = |own: i64, child: i64| {
        if child == 0 {
            1.0
        } else {
            float(own) / float(child)
        }
    };
    let transform = format!(
        "{} translate({} {}) scale({} {}) translate({} {})",
        frame.about_centre(),
        frame.x,
        frame.y,
        compact(ratio(frame.w, cw)),
        compact(ratio(frame.h, ch)),
        -cx0,
        -cy0
    );
    Ok(format!(
        "<g transform=\"{transform}\">{}</g>",
        walk(canvas, element)?
    ))
}
