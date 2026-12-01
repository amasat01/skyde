//! The allowlist cleaner of the share feed: slide markup in, markup out that holds only listed
//! tags and attributes, escaped text and small data pictures.
//!
//! The reader follows the HTML tokenizer the page's own serializer is read by: tags and their
//! attributes as a browser splits them, raw-text elements whose content is text, comments and
//! declarations dropped. An element outside the list (or a private one) goes with its content.

use crate::pytext::{is_space, is_word, strip};

/// The cut of the markup read, in characters.
const MAX_INPUT: usize = 3_000_000;
/// The longest cleaned markup the share process accepts, in characters.
const MAX_OUTPUT: usize = 8_000_000;
/// The longest attribute value kept, in characters.
const MAX_VALUE: usize = 30_000;

const TAGS: &[&str] = &[
    "div",
    "span",
    "p",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "ul",
    "ol",
    "li",
    "strong",
    "em",
    "b",
    "i",
    "u",
    "s",
    "br",
    "code",
    "pre",
    "blockquote",
    "table",
    "thead",
    "tbody",
    "tr",
    "th",
    "td",
    "img",
    "a",
    "svg",
    "g",
    "path",
    "rect",
    "circle",
    "ellipse",
    "line",
    "polyline",
    "polygon",
    "defs",
    "marker",
];
const VOID: &[&str] = &[
    "br", "img", "hr", "input", "meta", "link", "source", "wbr", "col", "area", "base", "embed",
    "param", "track",
];
const ATTRS: &[&str] = &[
    "class",
    "d",
    "x",
    "y",
    "width",
    "height",
    "cx",
    "cy",
    "r",
    "rx",
    "ry",
    "x1",
    "y1",
    "x2",
    "y2",
    "points",
    "viewbox",
    "fill",
    "stroke",
    "stroke-width",
    "stroke-dasharray",
    "stroke-linecap",
    "stroke-linejoin",
    "stroke-opacity",
    "fill-opacity",
    "opacity",
    "transform",
    "preserveaspectratio",
    "markerwidth",
    "markerheight",
    "refx",
    "refy",
    "orient",
    "marker-end",
    "colspan",
    "rowspan",
    "alt",
];
const DATA: &[&str] = &[
    "data-layout",
    "data-themed",
    "data-text",
    "data-bg",
    "data-region",
];
/// Class names whose element (and content) never leaves.
const PRIVATE: &[&str] = &[
    "out",
    "output",
    "err",
    "error",
    "traceback",
    "stderr",
    "stdout",
    "runb",
    "terminal",
    "gauges",
    "h",
    "grip",
    "unrevealed",
];
/// Attributes whose element never leaves (`data-hidden`: a cell with `show: none`).
const PRIVATE_ATTR: &[&str] = &[
    "data-output",
    "data-terminal",
    "data-gauges",
    "data-web",
    "data-control",
    "data-media",
    "data-hidden",
    "data-nooutput",
];
/// Content a browser reads as text, not as tags.
const RAW: &[&str] = &[
    "noscript",
    "xmp",
    "iframe",
    "noembed",
    "noframes",
    "textarea",
    "title",
    "plaintext",
    "script",
    "style",
];
/// The raw-text elements the tokenizer itself enters raw mode for.
const RAW_BY_THE_TOKENIZER: &[&str] = &["script", "style", "xmp", "iframe", "noembed", "noframes"];
/// The elements whose text still carries character references.
const ESCAPABLE: &[&str] = &["textarea", "title"];

/// `text` cleaned: only listed tags, attributes and pictures stay, and "" when the result is too
/// big for the share process.
#[must_use]
pub fn clean_html(text: &str) -> String {
    let mut cleaner = Cleaner {
        raw: text.chars().take(MAX_INPUT).collect(),
        cdata: None,
        escapable: true,
        out: Vec::new(),
        drop: Vec::new(),
        open: Vec::new(),
    };
    // the whole text is fed once; what the first pass leaves (an unfinished tag) is read at the end
    cleaner.goahead(false);
    cleaner.goahead(true);
    let mut out = cleaner.out.concat();
    out.extend(cleaner.open.iter().rev().map(|tag| format!("</{tag}>")));
    if out.chars().count() <= MAX_OUTPUT {
        out
    } else {
        String::new()
    }
}

/// The reader and what it keeps.
struct Cleaner {
    /// The text not yet read.
    raw: Vec<char>,
    /// The element whose raw text is being read.
    cdata: Option<String>,
    /// Whether the raw text carries character references.
    escapable: bool,
    /// Pieces of cleaned markup.
    out: Vec<String>,
    /// The open elements being dropped; a void or self-closing tag inside one cannot end the drop.
    drop: Vec<String>,
    /// The open kept elements, so unbalanced input still yields balanced output.
    open: Vec<String>,
}

fn is_blank(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r' | '\u{c}' | ' ')
}

/// A character that ends a tag name.
fn ends_name(c: char) -> bool {
    is_blank(c) || c == '/' || c == '>'
}

fn starts_with(raw: &[char], at: usize, text: &str) -> bool {
    text.chars()
        .enumerate()
        .all(|(n, c)| raw.get(at + n) == Some(&c))
}

fn find(raw: &[char], from: usize, text: &str) -> Option<usize> {
    (from..raw.len()).find(|&at| starts_with(raw, at, text))
}

fn is_letter_at(raw: &[char], at: usize) -> bool {
    raw.get(at).is_some_and(char::is_ascii_alphabetic)
}

impl Cleaner {
    /// Read the text as far as it can be before more could change its meaning; with `end`, as if
    /// nothing followed.
    fn goahead(&mut self, end: bool) {
        let raw = std::mem::take(&mut self.raw);
        let n = raw.len();
        let mut i = 0;
        while i < n {
            let Some(j) = self.next_markup(&raw, i) else {
                break;
            };
            if i < j {
                self.text_between(&raw[i..j]);
            }
            i = j;
            if i == n {
                break;
            }
            let k = if is_letter_at(&raw, i + 1) {
                self.parse_starttag(&raw, i)
            } else if starts_with(&raw, i, "</") {
                self.parse_endtag(&raw, i)
            } else if starts_with(&raw, i, "<!--") {
                parse_comment(&raw, i)
            } else if starts_with(&raw, i, "<?") {
                find(&raw, i + 2, ">").map(|at| at + 1)
            } else if starts_with(&raw, i, "<!") {
                parse_declaration(&raw, i)
            } else if i + 1 < n || end {
                self.data("<");
                Some(i + 1)
            } else {
                break;
            };
            let Some(k) = k else {
                if !end {
                    break;
                }
                // the text ends inside the construct: a comment, declaration or tag is lost, a
                // lone `</` is text
                if starts_with(&raw, i, "</") && i + 2 == n {
                    self.data("</");
                }
                i = n;
                continue;
            };
            i = k;
        }
        if end && i < n {
            self.text_between(&raw[i..n]);
            i = n;
        }
        self.raw = raw[i..].to_vec();
    }

    /// Where the next tag or the end of the text lies after `i`; none when more text may follow.
    fn next_markup(&self, raw: &[char], i: usize) -> Option<usize> {
        let n = raw.len();
        let Some(element) = &self.cdata else {
            if let Some(at) = (i..n).find(|&at| raw[at] == '<') {
                return Some(at);
            }
            // a reference cut in half at the end waits for the rest of the text
            let from = i.max(n.saturating_sub(34));
            let ampersand = (from..n).rev().find(|&at| raw[at] == '&');
            let waiting =
                ampersand.is_some_and(|at| !raw[at..].iter().any(|&c| is_blank(c) || c == ';'));
            return if waiting { None } else { Some(n) };
        };
        if element == "plaintext" {
            return Some(n);
        }
        // raw text ends at the end tag of its element
        (i..n).find(|&at| {
            starts_with(raw, at, "</")
                && raw[at + 2..]
                    .iter()
                    .zip(element.chars())
                    .filter(|&(a, b)| a.eq_ignore_ascii_case(&b))
                    .count()
                    == element.len()
                && raw
                    .get(at + 2 + element.len())
                    .is_some_and(|&c| ends_name(c))
        })
    }

    /// Text between two tags: character references are read unless the element is raw text.
    fn text_between(&mut self, chars: &[char]) {
        let text: String = chars.iter().collect();
        if self.escapable {
            self.data(&unescape(&text));
        } else {
            self.data(&text);
        }
    }

    fn data(&mut self, text: &str) {
        if self.drop.is_empty() {
            self.out.push(
                text.replace('&', "&amp;")
                    .replace('<', "&lt;")
                    .replace('>', "&gt;"),
            );
        }
    }

    /// Read the start tag at `i`; its end, or none while it is unfinished.
    fn parse_starttag(&mut self, raw: &[char], i: usize) -> Option<usize> {
        let endpos = tag_end(raw, i + 1);
        if raw[endpos - 1] != '>' {
            return None;
        }
        let name_end = (i + 2..endpos)
            .find(|&at| ends_name(raw[at]))
            .unwrap_or(endpos);
        let tag: String = raw[i + 1..name_end]
            .iter()
            .collect::<String>()
            .to_lowercase();
        let mut k = skip_after_name(raw, name_end);
        let mut attrs: Vec<(String, Option<String>)> = Vec::new();
        while k < endpos {
            let Some((name, value, next)) = attribute(raw, k) else {
                break;
            };
            attrs.push((name, value));
            k = next;
        }
        let rest: String = raw[k..endpos].iter().collect();
        let rest = strip(&rest);
        if rest != ">" && rest != "/>" {
            // a tag that does not end as one is text
            self.data(&raw[i..endpos].iter().collect::<String>());
            return Some(endpos);
        }
        if rest.ends_with("/>") {
            self.start(&tag, attrs, true);
        } else {
            self.start(&tag, attrs, false);
            if RAW_BY_THE_TOKENIZER.contains(&tag.as_str()) || tag == "plaintext" {
                self.enter_raw(&tag, false);
            } else if ESCAPABLE.contains(&tag.as_str()) {
                self.enter_raw(&tag, true);
            }
        }
        Some(endpos)
    }

    /// Read the end tag at `i`; its end, or none while it is unfinished.
    fn parse_endtag(&mut self, raw: &[char], i: usize) -> Option<usize> {
        let close = find(raw, i + 2, ">")?;
        if !is_letter_at(raw, i + 2) {
            // `</>` is ignored, anything else is a comment
            return Some(close + 1);
        }
        let endpos = tag_end(raw, i + 2);
        if raw[endpos - 1] != '>' {
            return None;
        }
        let name_end = (i + 3..endpos)
            .find(|&at| ends_name(raw[at]))
            .unwrap_or(endpos);
        let tag: String = raw[i + 2..name_end]
            .iter()
            .collect::<String>()
            .to_lowercase();
        self.end(&tag);
        self.cdata = None;
        self.escapable = true;
        Some(endpos)
    }

    fn enter_raw(&mut self, tag: &str, escapable: bool) {
        self.cdata = Some(tag.to_lowercase());
        self.escapable = escapable;
    }

    /// Keep an element when its tag, attributes and classes are allowed; images only as small
    /// data pictures. `closed`: it was written as `<x/>`.
    fn start(&mut self, tag: &str, attrs: Vec<(String, Option<String>)>, closed: bool) {
        let mut attributes: Vec<(String, String)> = Vec::new();
        for (name, value) in attrs {
            let value = value.unwrap_or_default();
            match attributes.iter_mut().find(|(k, _)| *k == name) {
                Some(pair) => pair.1 = value,
                None => attributes.push((name, value)),
            }
        }
        let get = |name: &str| {
            attributes
                .iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.as_str())
        };
        if RAW.contains(&tag) {
            // what follows up to `</tag>` is text (dropped below: no raw tag is listed)
            self.enter_raw(tag, false);
        }
        let classes = get("class").unwrap_or_default();
        let private = !TAGS.contains(&tag)
            || attributes
                .iter()
                .any(|(k, _)| PRIVATE_ATTR.contains(&k.as_str()))
            || classes
                .split(is_space)
                .any(|class| PRIVATE.contains(&class))
            || (tag == "img" && !is_data_image(get("src").unwrap_or_default()));
        if !self.drop.is_empty() || private {
            // `<x/>` counts as an open tag here, as a browser reads it: the more is dropped, the
            // safer
            if !VOID.contains(&tag) {
                self.drop.push(tag.to_owned());
            }
            return;
        }
        let kept: String = attributes
            .iter()
            .filter_map(|(name, value)| {
                let value: String = value.chars().take(MAX_VALUE).collect();
                kept_value(tag, name, &value)
                    .map(|value| format!(" {name}=\"{}\"", escape_attribute(&value)))
            })
            .collect();
        self.out.push(format!("<{tag}{kept}>"));
        if !VOID.contains(&tag) {
            self.open.push(tag.to_owned());
            if closed {
                self.end(tag);
            }
        }
    }

    /// Close the matching dropped or kept element; kept elements opened inside it close first.
    fn end(&mut self, tag: &str) {
        if !self.drop.is_empty() {
            if self.drop.iter().any(|open| open == tag) {
                while self.drop.pop().is_some_and(|open| open != tag) {}
            }
        } else if self.open.iter().any(|open| open == tag) {
            while let Some(open) = self.open.pop() {
                self.out.push(format!("</{open}>"));
                if open == tag {
                    break;
                }
            }
        }
    }
}

/// The value of attribute `name` as the element keeps it, or none when it is dropped.
fn kept_value(tag: &str, name: &str, value: &str) -> Option<String> {
    if name == "src" && tag == "img" {
        Some(value.to_owned())
    } else if name == "style" {
        let css = value
            .split(';')
            .filter(|decl| is_declaration(strip(decl)) && !bad_css(decl))
            .map(strip)
            .collect::<Vec<_>>()
            .join(";");
        (!css.is_empty()).then_some(css)
    } else if (ATTRS.contains(&name) || DATA.contains(&name))
        && (name != "class" || value.chars().all(|c| is_word(c) || c == ' ' || c == '-'))
    {
        Some(value.to_owned())
    } else {
        None
    }
}

/// `name: value` with a lower-case property name and no braces or angle brackets in the value.
fn is_declaration(decl: &str) -> bool {
    let name_len = decl
        .chars()
        .take_while(|c| c.is_ascii_lowercase() || *c == '-')
        .count();
    let rest = decl[name_len..].trim_start_matches(is_space);
    name_len > 0
        && rest
            .strip_prefix(':')
            .is_some_and(|v| !v.contains(['{', '}', '<', '>']))
}

/// True when a style declaration could load something or run code.
#[must_use]
pub fn bad_css(decl: &str) -> bool {
    // letters are compared case-blind, the way the check has always read them
    let folded: String = decl
        .chars()
        .map(|c| match c {
            '\u{131}' | '\u{130}' => 'i',
            '\u{17f}' => 's',
            '\u{212a}' => 'k',
            c => c.to_ascii_lowercase(),
        })
        .collect();
    [
        "url(",
        "expression",
        "@import",
        "javascript",
        "behavior",
        "\\",
    ]
    .iter()
    .any(|bad| folded.contains(bad))
}

/// True for `data:image/<png|jpeg|gif|webp>;base64,<payload>` (a final line feed is allowed).
fn is_data_image(src: &str) -> bool {
    let Some(rest) = src.strip_prefix("data:image/") else {
        return false;
    };
    let Some((kind, payload)) = rest.split_once(";base64,") else {
        return false;
    };
    let payload = payload.strip_suffix('\n').unwrap_or(payload);
    matches!(kind, "png" | "jpeg" | "gif" | "webp")
        && !payload.is_empty()
        && payload
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))
}

fn escape_attribute(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#x27;")
}

/// The end of the tag whose name starts at `from`: the name, the attributes as far as they read,
/// and a closing `>` when there is one.
fn tag_end(raw: &[char], from: usize) -> usize {
    let n = raw.len();
    let mut at = (from + 1..n).find(|&p| ends_name(raw[p])).unwrap_or(n);
    while at < n && (is_blank(raw[at]) || raw[at] == '/') {
        at += 1;
    }
    while at < n && starts_attribute(raw, at) {
        at += 1;
        while at < n && !(is_blank(raw[at]) || matches!(raw[at], '/' | '=' | '>')) {
            at += 1;
        }
        at = value_end(raw, at).unwrap_or(at);
        while at < n && (is_blank(raw[at]) || raw[at] == '/') {
            at += 1;
        }
    }
    if at < n && raw[at] == '>' { at + 1 } else { at }
}

/// True when an attribute name may start at `at`: after a quote, a blank or a slash, and not on
/// one of the characters that end names.
fn starts_attribute(raw: &[char], at: usize) -> bool {
    let after = at > 0 && (is_blank(raw[at - 1]) || matches!(raw[at - 1], '\'' | '"' | '/'));
    after && !ends_name(raw[at])
}

/// The end of an attribute's value (`= value`) starting at `at`, none when there is no value.
fn value_end(raw: &[char], at: usize) -> Option<usize> {
    let n = raw.len();
    let mut p = at;
    while p < n && is_blank(raw[p]) {
        p += 1;
    }
    if raw.get(p) != Some(&'=') {
        return None;
    }
    p += 1;
    let blanks_from = p;
    while p < n && is_blank(raw[p]) {
        p += 1;
    }
    match raw.get(p) {
        Some(&quote @ ('\'' | '"')) => {
            if let Some(close) = (p + 1..n).find(|&q| raw[q] == quote) {
                return Some(close + 1);
            }
            // an unclosed quote: the blanks before it are given back, leaving an empty value
            (p > blanks_from).then(|| p - 1)
        }
        _ => Some(
            (p..n)
                .find(|&q| raw[q] == '>' || is_blank(raw[q]))
                .unwrap_or(n),
        ),
    }
}

/// The position after the blanks and slashes (not before `>`) that follow a tag name.
fn skip_after_name(raw: &[char], mut at: usize) -> usize {
    while at < raw.len() && (is_blank(raw[at]) || (raw[at] == '/' && raw.get(at + 1) != Some(&'>')))
    {
        at += 1;
    }
    at
}

/// The attribute at `at`: its lower-case name, its value (character references read) and the
/// position after it and the space that follows.
fn attribute(raw: &[char], at: usize) -> Option<(String, Option<String>, usize)> {
    if !starts_attribute(raw, at) {
        return None;
    }
    let n = raw.len();
    let mut p = at + 1;
    while p < n && !(is_blank(raw[p]) || matches!(raw[p], '/' | '=' | '>')) {
        p += 1;
    }
    let name: String = raw[at..p].iter().collect::<String>().to_lowercase();
    let end = value_end(raw, p);
    let value = end.map(|end| {
        let mut start = p;
        while is_blank(raw[start]) {
            start += 1;
        }
        start += 1; // the `=`
        while start < end && is_blank(raw[start]) {
            start += 1;
        }
        let mut value: &[char] = &raw[start..end];
        if let [first @ ('\'' | '"'), .., last] = value
            && first == last
        {
            value = &value[1..value.len() - 1];
        }
        let value: String = value.iter().collect();
        if value.is_empty() {
            value
        } else {
            unescape_attribute(&value)
        }
    });
    Some((name, value, skip_after_name(raw, end.unwrap_or(p))))
}

/// The end of the comment at `i`, none while it is unfinished.
fn parse_comment(raw: &[char], i: usize) -> Option<usize> {
    // an empty comment is closed by the first `>` or `->`, ahead of a later `-->`
    if raw.get(i + 4) == Some(&'>') {
        return Some(i + 5);
    }
    if starts_with(raw, i + 4, "->") {
        return Some(i + 6);
    }
    (i + 4..raw.len()).find_map(|at| {
        if starts_with(raw, at, "-->") {
            Some(at + 3)
        } else if starts_with(raw, at, "--!>") {
            Some(at + 4)
        } else {
            None
        }
    })
}

/// The end of the declaration (`<!doctype`, `<![CDATA[`, or a bogus comment) at `i`.
fn parse_declaration(raw: &[char], i: usize) -> Option<usize> {
    if starts_with(raw, i, "<![CDATA[") {
        return find(raw, i + 9, "]]>").map(|at| at + 3);
    }
    let from = if raw.len() >= i + 9
        && raw[i..i + 9]
            .iter()
            .collect::<String>()
            .eq_ignore_ascii_case("<!doctype")
    {
        i + 9
    } else {
        i + 2
    };
    find(raw, from, ">").map(|at| at + 1)
}

/// The text with the character references of an element's content read.
#[must_use]
pub fn unescape(text: &str) -> String {
    reference_pass(text, false)
}

/// The text of an attribute value with its references read: named ones only when exact and not
/// followed by `=`.
fn unescape_attribute(text: &str) -> String {
    reference_pass(text, true)
}

/// The named references read: with and without the closing `;` where a browser reads both.
const NAMED: &[(&str, &str)] = &[
    ("amp;", "&"),
    ("amp", "&"),
    ("AMP;", "&"),
    ("AMP", "&"),
    ("lt;", "<"),
    ("lt", "<"),
    ("LT;", "<"),
    ("LT", "<"),
    ("gt;", ">"),
    ("gt", ">"),
    ("GT;", ">"),
    ("GT", ">"),
    ("quot;", "\""),
    ("quot", "\""),
    ("QUOT;", "\""),
    ("QUOT", "\""),
    ("nbsp;", "\u{a0}"),
    ("nbsp", "\u{a0}"),
    ("apos;", "'"),
];

/// The characters numbers 0x80 to 0x9f stand for in references (the Windows-1252 letters).
const WINDOWS_1252: [char; 32] = [
    '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}',
    '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
];

fn named(reference: &str) -> Option<&'static str> {
    NAMED
        .iter()
        .find(|(name, _)| *name == reference)
        .map(|(_, text)| *text)
}

/// The text a numeric reference stands for.
fn numeric(number: u32) -> String {
    let c = match number {
        0 | 0xd800..=0xdfff | 0x11_0000.. => Some('\u{fffd}'),
        0x0d => Some('\r'),
        0x80..=0x9f => Some(WINDOWS_1252[(number - 0x80) as usize]),
        0x1..=0x8 | 0xb | 0xe..=0x1f | 0x7f | 0xfdd0..=0xfdef => None,
        n if n & 0xfffe == 0xfffe => None,
        n => char::from_u32(n),
    };
    c.map(String::from).unwrap_or_default()
}

/// Read the references of `text`; `attribute` selects the stricter rule for attribute values.
fn reference_pass(text: &str, attribute: bool) -> String {
    if !text.contains('&') {
        return text.to_owned();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] != '&' {
            out.push(chars[i]);
            i += 1;
            continue;
        }
        let (text, used) =
            reference_at(&chars, i, attribute).unwrap_or_else(|| ("&".to_owned(), 1));
        out.push_str(&text);
        i += used;
    }
    out
}

/// The reading of the reference at `at` and the characters it takes, none when it is not one.
fn reference_at(chars: &[char], at: usize, attribute: bool) -> Option<(String, usize)> {
    let after = at + 1;
    if chars.get(after) == Some(&'#') {
        let hex = matches!(chars.get(after + 1), Some('x' | 'X'));
        let digits_from = after + 1 + usize::from(hex);
        let radix = if hex { 16 } else { 10 };
        let digits: Vec<u32> = chars[digits_from.min(chars.len())..]
            .iter()
            .map_while(|c| c.to_digit(radix))
            .collect();
        if digits.is_empty() {
            return None;
        }
        let number = digits
            .iter()
            .fold(0u32, |sum, d| sum.saturating_mul(radix).saturating_add(*d));
        let mut used = digits_from + digits.len() - at;
        let mut text = numeric(number);
        match chars.get(at + used) {
            Some(';') => used += 1,
            Some('=') if attribute => {
                used += 1;
                text.push('=');
            }
            _ => {}
        }
        return Some((text, used));
    }
    if attribute {
        return named_in_attribute(chars, at);
    }
    let run: String = chars[after..]
        .iter()
        .take(32)
        .take_while(|c| !matches!(c, '\t' | '\n' | '\u{c}' | ' ' | '<' | '&' | '#' | ';'))
        .collect();
    if run.is_empty() {
        return None;
    }
    let mut used = 1 + run.chars().count();
    let mut reference = run;
    if chars.get(at + used) == Some(&';') {
        reference.push(';');
        used += 1;
    }
    if let Some(text) = named(&reference) {
        return Some((text.to_owned(), used));
    }
    // the longest listed name the reference begins with is read, the rest stays as written
    let letters: Vec<char> = reference.chars().collect();
    (2..letters.len()).rev().find_map(|length| {
        let prefix: String = letters[..length].iter().collect();
        let rest: String = letters[length..].iter().collect();
        named(&prefix).map(|text| (format!("{text}{rest}"), used))
    })
}

/// A named reference in an attribute value: read only when it is exactly a listed name and is not
/// followed by `=`.
fn named_in_attribute(chars: &[char], at: usize) -> Option<(String, usize)> {
    let start = at + 1;
    if !chars.get(start).is_some_and(char::is_ascii_alphabetic) {
        return None;
    }
    let length = chars[start..]
        .iter()
        .take_while(|c| c.is_ascii_alphanumeric())
        .count();
    let name: String = chars[start..start + length].iter().collect();
    let mut used = 1 + length;
    let mut reference = name;
    match chars.get(at + used) {
        Some(';') => {
            reference.push(';');
            used += 1;
        }
        Some('=') => return None,
        _ => {}
    }
    named(&reference).map(|text| (text.to_owned(), used))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn references_are_read_with_the_browsers_numeric_rules_and_a_short_list_of_names() {
        assert_eq!(
            unescape("a &amp; b &lt;&#65;&#x42; &#0; &#150; &#xD800; &ampx &foo;"),
            "a & b <AB \u{fffd} – \u{fffd} &x &foo;"
        );
        assert_eq!(
            unescape_attribute("&amp;x=1&amp=2 &ampx &quot;"),
            "&x=1&amp=2 &ampx \""
        );
    }

    #[test]
    fn a_tag_that_does_not_close_is_lost_at_the_end_and_a_stray_bracket_is_text() {
        assert_eq!(clean_html("<p>a < b</p><p"), "<p>a &lt; b</p>");
        assert_eq!(clean_html("<div><p>x"), "<div><p>x</p></div>");
    }

    #[test]
    fn an_unclosed_quote_ends_the_tag_as_text() {
        assert_eq!(clean_html("<p class='a>x</p>"), "");
    }
}
