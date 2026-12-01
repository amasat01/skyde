//! Theme tokens and the generated layouts, derived from one page's sampled styles.

use serde_json::{Map, Value, json};

use super::super::{STAGE_H, STAGE_W, hex_color};

/// True when `value` is `#RRGGBB` (upper case): the only colour shape that reaches the CSS.
pub(super) fn is_hex(value: &str) -> bool {
    value.len() == 7
        && value.starts_with('#')
        && value[1..]
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'A'..=b'F').contains(&b))
}

/// True when `value` is a font family token: 1-64 letters, digits, `_`, spaces, `.`, `+` or `-`.
pub(super) fn is_font(value: &str) -> bool {
    (1..=64).contains(&value.chars().count())
        && value
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | ' ' | '.' | '+' | '-'))
}

/// (r, g, b) of a `#RRGGBB` string; a malformed one reads as black.
fn rgb(hex: &str) -> [f64; 3] {
    let channel = |at: usize| {
        hex.get(at..at + 2)
            .and_then(|pair| u8::from_str_radix(pair, 16).ok())
            .map_or(0.0, f64::from)
    };
    [channel(1), channel(3), channel(5)]
}

/// Rough luminance 0..1 of a `#RRGGBB` colour (Rec. 709 luma weights).
pub(super) fn luminance(hex: &str) -> f64 {
    let [red, green, blue] = rgb(hex);
    (0.2126 * red + 0.7152 * green + 0.0722 * blue) / 255.0
}

/// The colour `t` of the way from `a` to `b`.
pub(super) fn blend(a: &str, b: &str, t: f64) -> String {
    let (from, to) = (rgb(a), rgb(b));
    hex_color(std::array::from_fn(|i| {
        (to[i] - from[i]).mul_add(t, from[i])
    }))
}

/// Manhattan distance of two colours: how different two backgrounds look.
pub(super) fn distance(a: &str, b: &str) -> f64 {
    rgb(a).iter().zip(rgb(b)).map(|(x, y)| (x - y).abs()).sum()
}

/// (hue, lightness, saturation) of RGB channels in 0..1, as Python's `colorsys.rgb_to_hls`.
fn rgb_to_hls(r: f64, g: f64, b: f64) -> (f64, f64, f64) {
    let (high, low) = (r.max(g).max(b), r.min(g).min(b));
    let lightness = f64::midpoint(low, high);
    if (high - low).abs() < f64::EPSILON {
        return (0.0, lightness, 0.0);
    }
    let span = high - low;
    let saturation = if lightness <= 0.5 {
        span / (high + low)
    } else {
        span / (2.0 - high - low)
    };
    let (rc, gc, bc) = ((high - r) / span, (high - g) / span, (high - b) / span);
    let hue = if (r - high).abs() < f64::EPSILON {
        bc - gc
    } else if (g - high).abs() < f64::EPSILON {
        2.0 + rc - bc
    } else {
        4.0 + gc - rc
    };
    ((hue / 6.0).rem_euclid(1.0), lightness, saturation)
}

/// One channel of `colorsys.hls_to_rgb`.
fn hls_channel(m1: f64, m2: f64, hue: f64) -> f64 {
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

/// The colour with its hue turned by `degrees`; accent colours are derived from one brand colour
/// this way.
pub(super) fn rotate(hex: &str, degrees: f64) -> String {
    let [r, g, b] = rgb(hex).map(|v| v / 255.0);
    let (hue, lightness, saturation) = rgb_to_hls(r, g, b);
    let hue = (hue + degrees / 360.0).rem_euclid(1.0);
    if saturation == 0.0 {
        return hex_color([lightness * 255.0; 3]);
    }
    let m2 = if lightness <= 0.5 {
        lightness * (1.0 + saturation)
    } else {
        lightness + saturation - lightness * saturation
    };
    let m1 = 2.0 * lightness - m2;
    hex_color([
        hls_channel(m1, m2, hue + 1.0 / 3.0) * 255.0,
        hls_channel(m1, m2, hue) * 255.0,
        hls_channel(m1, m2, hue - 1.0 / 3.0) * 255.0,
    ])
}

/// The first family of a CSS font-family stack, unquoted; `None` when it fails the token shape.
pub(super) fn family(stack: &str) -> Option<String> {
    // a comma separates families only outside quotes: an even number of quote marks follows it
    let marks = |text: &str| text.chars().filter(|c| matches!(c, '"' | '\'')).count();
    let end = stack
        .char_indices()
        .find(|&(at, c)| c == ',' && marks(&stack[at + 1..]) % 2 == 0)
        .map_or(stack.len(), |(at, _)| at);
    let first = stack[..end].trim().trim_matches(['"', '\'']).trim();
    is_font(first).then(|| first.to_owned())
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

/// A sampled role (`h1`, `link`, ...), or `None` when the page has no such element.
fn role<'a>(sample: &'a Value, name: &str) -> Option<&'a Value> {
    Some(&sample[name]).filter(|v| v.is_object())
}

/// Theme tokens from sampled styles.
///
/// `accent3..6` are `accent1` rotated by 72, 144, 216 and 288 degrees; `dk`/`lt` are the darker
/// and lighter of the background and text colours (`dk2`/`lt2` blended 20% and 10% toward the
/// other). Only values of a valid shape are kept.
pub(super) fn tokens_from(sample: &Value) -> Map<String, Value> {
    let body = &sample["body"];
    let (bg, fg) = (text(body, "bg"), text(body, "fg"));
    let (link, h1, header) = (
        role(sample, "link"),
        role(sample, "h1"),
        role(sample, "header"),
    );
    // accent1: the first usable brand colour (link, heading, header band) that is not the text's
    let candidates = [
        link.map(|v| text(v, "fg")),
        h1.map(|v| text(v, "fg")),
        header.map(|v| text(v, "bg")),
    ];
    let accent1 = candidates
        .into_iter()
        .flatten()
        .find(|c| !c.is_empty() && *c != fg)
        .unwrap_or("#058DC7")
        .to_owned();
    let band = header
        .map(|v| text(v, "bg"))
        .filter(|b| distance(b, bg) > 40.0);
    let accent2 = match (band, h1) {
        (Some(b), _) if b != accent1 => b.to_owned(),
        (_, Some(h)) if ![fg, accent1.as_str()].contains(&text(h, "fg")) => {
            text(h, "fg").to_owned()
        }
        _ => rotate(&accent1, 30.0),
    };
    let (dk, lt) = if luminance(bg) < luminance(fg) {
        (bg, fg)
    } else {
        (fg, bg)
    };
    let mut tokens: Vec<(String, Option<String>)> = [
        ("--bg", bg.to_owned()),
        ("--fg", fg.to_owned()),
        ("--accent1", accent1.clone()),
        ("--accent2", accent2),
        ("--hlink", accent1.clone()),
        ("--dk1", dk.to_owned()),
        ("--lt1", lt.to_owned()),
        ("--dk2", blend(dk, lt, 0.2)),
        ("--lt2", blend(lt, dk, 0.1)),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), Some(v)))
    .collect();
    for (at, degrees) in [72.0, 144.0, 216.0, 288.0].into_iter().enumerate() {
        tokens.push((
            format!("--accent{}", at + 3),
            Some(rotate(&accent1, degrees)),
        ));
    }
    let head = role(sample, "h1").unwrap_or(body);
    tokens.push((
        "--font-head".into(),
        family(text(head, "family")).or_else(|| family(text(body, "family"))),
    ));
    tokens.push(("--font-body".into(), family(text(body, "family"))));
    if let Some(code) = role(sample, "pre").or_else(|| role(sample, "code")) {
        tokens.push(("--font-code".into(), family(text(code, "family"))));
        tokens.push(("--code-bg".into(), Some(text(code, "bg").to_owned())));
    }
    for (name, colour) in sample["hl"].as_object().into_iter().flatten() {
        tokens.push((name.clone(), colour.as_str().map(str::to_owned)));
    }
    if let Some(header) = header {
        tokens.push(("--header-bg".into(), Some(text(header, "bg").to_owned())));
        tokens.push(("--header-fg".into(), Some(text(header, "fg").to_owned())));
    }
    let mut kept = Map::new();
    for (name, value) in tokens {
        let valid = value.as_deref().is_some_and(|v| {
            if name.starts_with("--font") {
                is_font(v)
            } else {
                is_hex(v)
            }
        });
        if let (true, Some(value)) = (valid, value) {
            kept.insert(name, Value::String(value));
        }
    }
    kept
}

/// A placeholder box: position and size in percent of the slide, the font role, the size in
/// stage pixels, the colour and the alignment.
fn placeholder(
    rect: [u32; 4],
    size: u32,
    color: &str,
    font: &str,
    align: &str,
    valign: &str,
    bold: bool,
) -> Value {
    let [x, y, w, h] = rect;
    json!({"x": x, "y": y, "w": w, "h": h, "font": font, "size": size, "color": color,
           "align": align, "valign": valign, "bold": bold})
}

/// The background SVG of a generated layout: a solid fill and extra rectangles.
fn svg(fill: &str, rects: &str) -> String {
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {STAGE_W} {STAGE_H}\" \
         preserveAspectRatio=\"none\"><rect width=\"{STAGE_W}\" height=\"{STAGE_H}\" \
         fill=\"{fill}\"/>{rects}</svg>"
    )
}

/// The place of the site logo (width over height `ratio`) at the top left, in percent of the
/// stage: the `logo` box of every layout (a deck hides it per layout with `template_<layout>`).
fn logo_box(ratio: f64) -> Value {
    let (stage_w, stage_h) = (f64::from(STAGE_W), f64::from(STAGE_H));
    let band = stage_h * 0.07;
    let height = band * 0.62;
    json!({"x": 40.0 / stage_w * 100.0, "y": (band - height) / 2.0 / stage_h * 100.0,
           "w": height * ratio / stage_w * 100.0, "h": height / stage_h * 100.0})
}

/// The five generated layouts (title, default, two-cols, code, section) carrying the site's
/// header band and boxes, and their identity aliases. The site logo, given as its width over
/// height, is the `logo` box of every layout; the page draws the picture there.
pub(super) fn layouts_from(tokens: &Map<String, Value>, logo_ratio: Option<f64>) -> (Value, Value) {
    let token = |name: &str| tokens.get(name).and_then(Value::as_str);
    let (bg, fg) = (
        token("--bg").unwrap_or_default(),
        token("--fg").unwrap_or_default(),
    );
    let bar = token("--header-bg").filter(|h| distance(h, bg) > 40.0);
    let brand = bar.or_else(|| token("--accent1")).unwrap_or_default();
    let on = match (bar, token("--header-fg")) {
        (Some(_), Some(bar_text)) => bar_text,
        _ if luminance(brand) < 0.5 => "#FFFFFF",
        _ => "#000000",
    };
    let stripe = format!(
        "<rect width=\"{STAGE_W}\" height=\"{:.1}\" fill=\"{brand}\"/>",
        f64::from(STAGE_H) * 0.07
    );
    let b = |rect, size, color, font, align, valign, bold| {
        placeholder(rect, size, color, font, align, valign, bold)
    };
    let footer = || {
        (
            b([6, 93, 70, 5], 20, fg, "body", "l", "t", false),
            b([90, 93, 4, 5], 20, fg, "body", "r", "t", false),
        )
    };
    let title = b([6, 10, 88, 12], 64, fg, "head", "l", "m", true);
    let mut layouts = Map::new();
    let mut add = |name: &str, kind: &str, background: String, mut boxes: Value| {
        if let Some(ratio) = logo_ratio {
            boxes["logo"] = logo_box(ratio);
        }
        layouts.insert(
            name.to_owned(),
            json!({"type": kind, "background": background, "boxes": boxes}),
        );
    };
    add(
        "title",
        "title",
        svg(brand, ""),
        json!({"title": b([8, 30, 84, 22], 120, on, "head", "l", "b", true),
               "subtitle": b([8, 54, 84, 12], 44, on, "body", "l", "t", false)}),
    );
    let (foot, number) = footer();
    add(
        "default",
        "obj",
        svg(bg, &stripe),
        json!({"title": title, "body": b([6, 25, 88, 62], 36, fg, "body", "l", "t", false),
               "footer": foot, "slide_number": number}),
    );
    let (foot, number) = footer();
    add(
        "two-cols",
        "twoObj",
        svg(bg, &stripe),
        json!({"title": title, "body": b([6, 25, 42, 62], 34, fg, "body", "l", "t", false),
               "body2": b([52, 25, 42, 62], 34, fg, "body", "l", "t", false),
               "footer": foot, "slide_number": number}),
    );
    let (foot, number) = footer();
    add(
        "code",
        "titleOnly",
        svg(bg, &stripe),
        json!({"title": title, "footer": foot, "slide_number": number}),
    );
    let section = format!(
        "<rect width=\"{STAGE_W}\" height=\"{:.1}\" fill=\"{brand}\"/>",
        f64::from(STAGE_H) * 0.45
    );
    add(
        "section",
        "secHead",
        svg(bg, &section),
        json!({"title": b([8, 12, 84, 22], 96, on, "head", "l", "b", true),
               "subtitle": b([8, 50, 84, 10], 40, fg, "body", "l", "t", false)}),
    );
    let aliases: Map<String, Value> = layouts
        .keys()
        .map(|n| (n.clone(), Value::String(n.clone())))
        .collect();
    (Value::Object(layouts), Value::Object(aliases))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap is the test's failure")]

    use super::*;

    fn role_of(sel: &str, bg: &str, fg: &str, family: &str) -> Value {
        json!({"sel": sel, "bg": bg, "fg": fg, "family": family, "weight": "400"})
    }

    #[test]
    fn tokens_derivation_and_validation() {
        let sample = json!({
            "body": role_of("body", "#FFFFFF", "#000000", "\"Open Sans\", sans-serif"),
            "h1": role_of("h1", "#FFFFFF", "#000000", "x\"; } body{display:none} .y{a:\""),
            "link": role_of("a", "#FFFFFF", "#FF0000", "Arial"),
            "header": role_of("header", "#FEFEFE", "#000000", "Arial"),
            "hl": {"--hl-keyword": "#123456"},
        });
        let t = tokens_from(&sample);
        assert_eq!(t["--accent1"], "#FF0000");
        assert_eq!(t["--font-body"], "Open Sans");
        // a hostile family is dropped and falls back to the body's
        assert_eq!(t["--font-head"], "Open Sans");
        assert_eq!(t["--accent3"], rotate("#FF0000", 72.0));
        assert_ne!(t["--accent3"], t["--accent4"]);
        // the header is near the background and no second colour is left: the accent turned
        assert_eq!(t["--accent2"], rotate("#FF0000", 30.0));
        assert_eq!(
            (&t["--dk1"], &t["--lt1"]),
            (&json!("#000000"), &json!("#FFFFFF"))
        );
        assert_eq!(t["--hl-keyword"], "#123456");
        assert!(!t.contains_key("--font-code") && !t.contains_key("--code-bg"));
    }

    #[test]
    fn a_hue_turn_matches_the_standard_library_conversion() {
        // the oracle: Python's colorsys (rgb_to_hls, a turn of the hue, hls_to_rgb)
        for (from, degrees, expected) in [
            ("#FF0000", 72.0, "#CCFF00"),
            ("#FF0000", 144.0, "#00FF66"),
            ("#FF0000", 30.0, "#FF8000"),
            ("#808080", 90.0, "#808080"),
            ("#058DC7", 216.0, "#C7B305"),
            ("#CC3300", 288.0, "#CC00C2"),
        ] {
            assert_eq!(rotate(from, degrees), expected, "{from} by {degrees}");
        }
    }

    #[test]
    fn a_family_is_the_first_of_the_stack_unquoted() {
        assert_eq!(family("'Fira Sans', serif").as_deref(), Some("Fira Sans"));
        assert_eq!(
            family("\"A, B\", serif"),
            None,
            "a comma inside quotes stays in the name"
        );
        assert_eq!(family("Georgia,serif").as_deref(), Some("Georgia"));
    }

    #[test]
    fn the_layouts_carry_the_brand_band_and_the_logo_in_every_layout() {
        let tokens = tokens_from(&json!({
            "body": role_of("body", "#FAFAFA", "#222222", "Georgia"),
            "header": role_of("header", "#7B1FA2", "#FFFFFF", "Arial"),
            "hl": {},
        }));
        let (layouts, aliases) = layouts_from(&tokens, Some(3.0));
        let names: Vec<&str> = layouts
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(names, ["title", "default", "two-cols", "code", "section"]);
        assert_eq!(aliases["code"], "code");
        assert!(
            !layouts["default"]["background"]
                .as_str()
                .unwrap()
                .contains("<image")
        );
        // the logo's box keeps its ratio on the 1920 by 1080 stage
        let logo = &layouts["default"]["boxes"]["logo"];
        let ratio = logo["w"].as_f64().unwrap() * 1920.0 / (logo["h"].as_f64().unwrap() * 1080.0);
        assert!((ratio - 3.0).abs() < 1e-9);
        // the title and section layouts carry it at the same place
        for layout in ["title", "section"] {
            assert_eq!(layouts[layout]["boxes"]["logo"], *logo);
        }
        assert!(
            !layouts["title"]["background"]
                .as_str()
                .unwrap()
                .contains("<image")
        );
        assert_eq!(layouts["title"]["boxes"]["title"]["color"], "#FFFFFF");
    }
}
