//! The page's inline markup in a text item: `**bold**`, `*italic*`, `` `code` `` and
//! `<span style="color:#rrggbb;font-size:Npx">`, and the CSS-like values the page sends (colours,
//! gradients, numbers).

use skyde_service::Error;

/// One run of text with the markup that applied to it.
#[derive(Debug, PartialEq)]
pub struct Span {
    /// The text without its markup characters.
    pub text: String,
    /// Written as `**bold**`.
    pub bold: bool,
    /// Written as `*italic*`.
    pub italic: bool,
    /// Written as `` `code` ``.
    pub code: bool,
    /// The `style` attribute of a `<span>`.
    pub style: Option<String>,
}

fn plain(text: &str) -> Span {
    Span {
        text: text.to_owned(),
        bold: false,
        italic: false,
        code: false,
        style: None,
    }
}

/// The span that starts at byte `at` of `text` and the byte it ends at, trying the four forms in
/// the order bold, italic, code, span; each takes the shortest content (at least one character).
fn match_at(text: &str, at: usize) -> Option<(usize, Span)> {
    let rest = &text[at..];
    let delimited = |open: &str, close: &str| -> Option<(usize, &str)> {
        let body = rest.strip_prefix(open)?;
        let first = body.chars().next()?.len_utf8();
        let length = body[first..].find(close)? + first;
        Some((at + open.len() + length + close.len(), &body[..length]))
    };
    if let Some((end, body)) = delimited("**", "**") {
        return Some((
            end,
            Span {
                bold: true,
                ..plain(body)
            },
        ));
    }
    if let Some((end, body)) = delimited("*", "*") {
        return Some((
            end,
            Span {
                italic: true,
                ..plain(body)
            },
        ));
    }
    if let Some((end, body)) = delimited("`", "`") {
        return Some((
            end,
            Span {
                code: true,
                ..plain(body)
            },
        ));
    }
    let tag = rest.strip_prefix("<span style=\"")?;
    let (style, after) = tag.split_once("\">")?;
    if style.contains('"') {
        return None;
    }
    let (body, _) = after.split_once("</span>")?;
    let end = at + "<span style=\"".len() + style.len() + 2 + body.len() + "</span>".len();
    Some((
        end,
        Span {
            style: Some(style.to_owned()),
            ..plain(body)
        },
    ))
}

/// The runs of `text`: the plain stretches and the marked ones, in order.
#[must_use]
pub fn spans(text: &str) -> Vec<Span> {
    let mut out = Vec::new();
    let (mut start, mut at) = (0, 0);
    while at < text.len() {
        if let Some((end, span)) = match_at(text, at) {
            if start < at {
                out.push(plain(&text[start..at]));
            }
            out.push(span);
            (start, at) = (end, end);
        } else {
            at += text[at..].chars().next().map_or(1, char::len_utf8);
        }
    }
    if start < text.len() {
        out.push(plain(&text[start..]));
    }
    out
}

/// True when `text` has an image written as `![alt](path)`.
#[must_use]
pub fn has_image(text: &str) -> bool {
    images(text).next().is_some()
}

/// The paths of the images written as `![alt](path)` in `text`, in order.
pub fn images(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = text;
    std::iter::from_fn(move || {
        loop {
            let open = rest.find("![")?;
            let after = &rest[open + 2..];
            rest = after;
            let Some((alt, tail)) = after.split_once("](") else {
                continue;
            };
            if alt.contains(']') {
                continue;
            }
            let Some(close) = tail.find(')') else {
                continue;
            };
            let path = &tail[..close];
            if path.is_empty() || path.contains(char::is_whitespace) {
                continue;
            }
            rest = &tail[close..];
            return Some(path);
        }
    })
}

/// The first `#rrggbb` in a CSS string (not followed by another word character), upper-cased.
#[must_use]
pub fn rgb(css: &str) -> Option<String> {
    hex_colors(css).into_iter().next()
}

/// Every `#rrggbb` in a CSS string, upper-cased, in order.
#[must_use]
pub fn hex_colors(css: &str) -> Vec<String> {
    let mut found = Vec::new();
    for (at, _) in css.match_indices('#') {
        let digits = css
            .get(at + 1..at + 7)
            .filter(|d| d.bytes().all(|b| b.is_ascii_hexdigit()));
        let boundary = css[at + 1..]
            .chars()
            .nth(6)
            .is_none_or(|next| !(next.is_alphanumeric() || next == '_'));
        if let (Some(digits), true) = (digits, boundary) {
            found.push(digits.to_uppercase());
        }
    }
    found
}

/// The leading number of a CSS-like value (`12px`, `-3deg`); 0 when there is none.
///
/// # Errors
/// The leading characters look like a number but are not one (`1.2.3`).
pub fn leading_number(value: &str) -> Result<f64, Error> {
    let text = value.trim_start();
    let end = text
        .char_indices()
        .find(|(index, c)| !(c.is_ascii_digit() || *c == '.' || (*index == 0 && *c == '-')))
        .map_or(text.len(), |(index, _)| index);
    let number = &text[..end];
    if number.is_empty() || number == "-" {
        return Ok(0.0);
    }
    number
        .parse()
        .map_err(|_| Error::refused(format!("not a number: {value:?}"), 400))
}

/// The direction of a `linear-gradient(` in degrees (clockwise from up), or `None` when `css` is
/// not one. A gradient without a direction runs downwards, as CSS does.
///
/// # Errors
/// The angle is not a number.
pub fn gradient_angle(css: &str) -> Result<Option<f64>, Error> {
    let Some(args) = css.strip_prefix("linear-gradient(") else {
        return Ok(None);
    };
    let args = args.trim_start();
    if let Some((number, _)) = args.split_once("deg") {
        let numeric = number
            .chars()
            .all(|c| c.is_ascii_digit() || c == '.' || c == '-');
        if numeric && !number.is_empty() {
            let angle = number
                .parse()
                .map_err(|_| Error::refused(format!("not an angle: {number:?}"), 400))?;
            return Ok(Some(angle));
        }
    }
    let direction = args.strip_prefix("to ").and_then(|to| {
        [
            ("right", 90.0),
            ("left", 270.0),
            ("top", 0.0),
            ("bottom", 180.0),
        ]
        .into_iter()
        .find(|(name, _)| to.starts_with(name))
        .map(|(_, angle)| angle)
    });
    Ok(Some(direction.unwrap_or(180.0)))
}

/// The font size in pixels of a span's style (`font-size: 24px`), if it has one.
///
/// # Errors
/// The size is not a number.
pub fn span_size(style: &str) -> Result<Option<f64>, Error> {
    let Some(at) = style.find("font-size:") else {
        return Ok(None);
    };
    let value = style[at + "font-size:".len()..].trim_start();
    let end = value
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(value.len());
    if end == 0 || !value[end..].starts_with("px") {
        return Ok(None);
    }
    value[..end]
        .parse()
        .map(Some)
        .map_err(|_| Error::refused(format!("not a size: {value:?}"), 400))
}

/// The kind of a markdown line the text boxes treat specially.
pub enum Line<'a> {
    /// `# text`: the level (1 to 6) and the text.
    Heading(usize, &'a str),
    /// `- text`, `1. text`: the text after the marker.
    Bullet(&'a str),
    /// Any other line.
    Text(&'a str),
}

/// The kind of `line`.
#[must_use]
pub fn classify(line: &str) -> Line<'_> {
    let hashes = line.bytes().take_while(|b| *b == b'#').count();
    if (1..=6).contains(&hashes) {
        let rest = &line[hashes..];
        if rest.starts_with(char::is_whitespace) {
            return Line::Heading(hashes, rest.trim_start());
        }
    }
    let body = line.trim_start();
    let marker = match body.chars().next() {
        Some('-' | '*' | '+') => 1,
        Some(c) if c.is_ascii_digit() => {
            let digits = body.bytes().take_while(u8::is_ascii_digit).count();
            if matches!(body[digits..].chars().next(), Some('.' | ')')) {
                digits + 1
            } else {
                0
            }
        }
        _ => 0,
    };
    if marker > 0 && body[marker..].starts_with(char::is_whitespace) {
        return Line::Bullet(body[marker..].trim_start());
    }
    Line::Text(line)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap is the test's failure")]

    use super::*;

    #[test]
    fn inline_markup_splits_into_runs_with_their_formats() {
        let got = spans("a **b** c *d* `e` <span style=\"color:#ff0000\">f</span> g");
        let words: Vec<_> = got.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(words, ["a ", "b", " c ", "d", " ", "e", " ", "f", " g"]);
        assert!(got[1].bold && got[3].italic && got[5].code);
        assert_eq!(got[7].style.as_deref(), Some("color:#ff0000"));
    }

    #[test]
    fn unmatched_markers_stay_text() {
        assert_eq!(spans("2 * 3 and `open"), vec![plain("2 * 3 and `open")]);
        assert_eq!(
            spans("é**ü**"),
            vec![
                plain("é"),
                Span {
                    bold: true,
                    ..plain("ü")
                }
            ]
        );
    }

    #[test]
    fn css_values_are_read_by_their_shape() {
        assert_eq!(
            rgb("linear-gradient(90deg, #ff0000, #0000ff)").as_deref(),
            Some("FF0000")
        );
        assert_eq!(hex_colors("#00ff00 0%, #112233 100%"), ["00FF00", "112233"]);
        assert_eq!(hex_colors("#1234567 var(--accent1)"), Vec::<String>::new());
        assert_eq!(
            gradient_angle("linear-gradient(to top, #fff)").unwrap(),
            Some(0.0)
        );
        assert_eq!(
            gradient_angle("linear-gradient(-45deg, red)").unwrap(),
            Some(-45.0)
        );
        assert_eq!(
            gradient_angle("linear-gradient(red, blue)").unwrap(),
            Some(180.0)
        );
        assert_eq!(gradient_angle("#ff0000").unwrap(), None);
        assert!((leading_number("  -3deg").unwrap() + 3.0).abs() < 1e-12);
        assert!(leading_number("none").unwrap().abs() < 1e-12);
        assert_eq!(
            span_size("color:#fff; font-size: 24px").unwrap(),
            Some(24.0)
        );
    }

    #[test]
    fn lines_are_headings_bullets_or_text_and_images_are_found() {
        assert!(matches!(classify("## Two"), Line::Heading(2, "Two")));
        assert!(matches!(classify("####### seven"), Line::Text(_)));
        assert!(matches!(classify("  - item"), Line::Bullet("item")));
        assert!(matches!(classify("3) item"), Line::Bullet("item")));
        assert!(matches!(classify("**bold** text"), Line::Text(_)));
        assert_eq!(
            images("a ![x](sub/p.png) b ![](q.png)").collect::<Vec<_>>(),
            ["sub/p.png", "q.png"]
        );
        assert!(!has_image("![x](has space.png)"));
    }
}
