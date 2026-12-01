//! Syntax colours for code in the export: a small tokenizer for Python-like code (comments,
//! strings, numbers, keywords, definitions and calls) and the palette the runs are coloured with.

/// What a stretch of code is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Anything not coloured.
    Plain,
    /// A keyword (`def`, `return`, `None`...).
    Keyword,
    /// A string literal.
    Str,
    /// A number.
    Number,
    /// A comment to the end of the line.
    Comment,
    /// A function being defined or called.
    Func,
    /// A class being defined.
    Type,
}

/// The six syntax colours, as `RRGGBB`.
#[derive(Clone, Debug)]
pub struct Palette {
    /// Keywords.
    pub keyword: String,
    /// Strings.
    pub string: String,
    /// Numbers.
    pub number: String,
    /// Comments.
    pub comment: String,
    /// Functions.
    pub func: String,
    /// Types.
    pub kind: String,
}

impl Palette {
    /// The palette of the page's `--hl-*` tokens sent as `{keyword, string, number, comment, func,
    /// type}`; any colour missing from `sent` (or the whole of it) is the page's own default for a
    /// text colour `fg` (light text on a dark slide, dark text on a light one).
    #[must_use]
    pub fn of(sent: Option<&serde_json::Value>, fg: Option<&str>) -> Palette {
        let dark_text = fg.is_none_or(|hex| luminance(hex) < 0.4);
        let defaults = if dark_text {
            ["B3340A", "2A6E12", "8A5300", "5B6673", "0B5C99", "0A6B78"]
        } else {
            ["FF9A6C", "8FD672", "FFC66D", "98A6B5", "6CC4FF", "24CBE5"]
        };
        let pick = |name: &str, default: &str| {
            sent.and_then(|tokens| tokens[name].as_str())
                .and_then(super::markup::rgb)
                .unwrap_or_else(|| default.to_owned())
        };
        Palette {
            keyword: pick("keyword", defaults[0]),
            string: pick("string", defaults[1]),
            number: pick("number", defaults[2]),
            comment: pick("comment", defaults[3]),
            func: pick("func", defaults[4]),
            kind: pick("type", defaults[5]),
        }
    }

    /// The colour of a kind of code; `None` for plain code.
    #[must_use]
    pub fn colour(&self, kind: Kind) -> Option<&str> {
        match kind {
            Kind::Plain => None,
            Kind::Keyword => Some(&self.keyword),
            Kind::Str => Some(&self.string),
            Kind::Number => Some(&self.number),
            Kind::Comment => Some(&self.comment),
            Kind::Func => Some(&self.func),
            Kind::Type => Some(&self.kind),
        }
    }
}

/// The relative luminance (0..1) of a colour `RRGGBB` or `#RRGGBB`; 0 when it is neither.
#[must_use]
pub fn luminance(hex: &str) -> f64 {
    let digits = hex.trim_start_matches('#');
    let channel = |at: usize| {
        digits
            .get(at..at + 2)
            .and_then(|c| u8::from_str_radix(c, 16).ok())
            .map_or(0.0, f64::from)
    };
    (0.2126 * channel(0) + 0.7152 * channel(2) + 0.0722 * channel(4)) / 255.0
}

const KEYWORDS: [&str; 35] = [
    "False", "None", "True", "and", "as", "assert", "async", "await", "break", "class", "continue",
    "def", "del", "elif", "else", "except", "finally", "for", "from", "global", "if", "import",
    "in", "is", "lambda", "nonlocal", "not", "or", "pass", "raise", "return", "try", "while",
    "with", "yield",
];

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The end (a byte offset) of the string whose body starts at `body_start` of `line`, and whether
/// it runs on to the next line (a triple-quoted one still open).
fn string_end(line: &str, body_start: usize, quote: &str) -> (usize, bool) {
    let mut at = body_start;
    while at < line.len() {
        let rest = &line[at..];
        if let Some(escaped) = rest.strip_prefix('\\') {
            at += 1 + escaped.chars().next().map_or(0, char::len_utf8);
        } else if rest.starts_with(quote) {
            return (at + quote.len(), false);
        } else {
            at += rest.chars().next().map_or(1, char::len_utf8);
        }
    }
    (line.len(), quote.len() == 3)
}

/// The tokens of each line of `code`: (text, kind) pieces that together are the line again.
#[must_use]
pub fn tokens(code: &str) -> Vec<Vec<(String, Kind)>> {
    let mut open: Option<&str> = None; // the quote of a triple-quoted string still open
    let mut out = Vec::new();
    for line in code.lines() {
        let mut pieces: Vec<(String, Kind)> = Vec::new();
        let mut push = |text: &str, kind: Kind| match pieces.last_mut() {
            Some((last, last_kind)) if *last_kind == kind => last.push_str(text),
            _ => pieces.push((text.to_owned(), kind)),
        };
        let mut at = 0;
        let mut after_word = "";
        if let Some(quote) = open {
            let (end, still) = string_end(line, 0, quote);
            open = still.then_some(quote);
            push(&line[..end], Kind::Str);
            at = end;
        }
        while at < line.len() {
            let rest = &line[at..];
            let c = rest.chars().next().unwrap_or(' ');
            if c == '#' {
                push(rest, Kind::Comment);
                break;
            }
            if c == '"' || c == '\'' {
                let quote = ["\"\"\"", "'''", "\"", "'"]
                    .into_iter()
                    .find(|q| rest.starts_with(q))
                    .unwrap_or("'");
                let (end, still) = string_end(line, at + quote.len(), quote);
                open = still.then_some(quote);
                push(&line[at..end], Kind::Str);
                at = end;
            } else if c.is_ascii_digit() {
                let len = rest
                    .find(|x: char| !(x.is_alphanumeric() || x == '.' || x == '_'))
                    .unwrap_or(rest.len());
                push(&rest[..len], Kind::Number);
                at += len;
            } else if is_word(c) {
                let len = rest.find(|x: char| !is_word(x)).unwrap_or(rest.len());
                let word = &rest[..len];
                let calls = rest[len..].starts_with('(');
                let kind = match after_word {
                    "def" => Kind::Func,
                    "class" => Kind::Type,
                    _ if KEYWORDS.contains(&word) => Kind::Keyword,
                    _ if calls => Kind::Func,
                    _ => Kind::Plain,
                };
                after_word = if kind == Kind::Keyword { word } else { "" };
                push(word, kind);
                at += len;
            } else {
                push(&rest[..c.len_utf8()], Kind::Plain);
                at += c.len_utf8();
            }
        }
        out.push(pieces);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(code: &str) -> Vec<(String, Kind)> {
        tokens(code).concat()
    }

    #[test]
    fn code_is_split_into_comments_strings_numbers_keywords_and_definitions() {
        let got = kinds("def f(x): return 'a#b' + 1.5  # why");
        let of = |text: &str| got.iter().find(|(t, _)| t == text).map(|(_, k)| *k);
        assert_eq!(of("def"), Some(Kind::Keyword));
        assert_eq!(of("f"), Some(Kind::Func));
        assert_eq!(of("'a#b'"), Some(Kind::Str)); // a # inside a string is no comment
        assert_eq!(of("1.5"), Some(Kind::Number));
        assert_eq!(of("# why"), Some(Kind::Comment));
        assert_eq!(kinds("class Point:")[2], ("Point".to_owned(), Kind::Type));
    }

    #[test]
    fn a_triple_quoted_string_spans_lines_and_the_lines_join_back_to_the_code() {
        let code = "x = \"\"\"a\n  b # not a comment\"\"\"\ny = 2";
        let lines = tokens(code);
        assert_eq!(lines.len(), 3);
        assert!(lines[1].iter().all(|(_, kind)| *kind == Kind::Str));
        let joined: Vec<String> = lines
            .iter()
            .map(|l| l.iter().map(|(t, _)| t.as_str()).collect())
            .collect();
        assert_eq!(joined.join("\n"), code);
    }

    #[test]
    fn the_palette_follows_the_text_colour_unless_the_page_sent_its_own() {
        assert_eq!(Palette::of(None, Some("101010")).keyword, "B3340A");
        assert_eq!(Palette::of(None, Some("F0F0F0")).keyword, "FF9A6C");
        let sent = serde_json::json!({"keyword": "#112233"});
        let palette = Palette::of(Some(&sent), Some("F0F0F0"));
        assert_eq!(
            (palette.keyword.as_str(), palette.string.as_str()),
            ("112233", "8FD672")
        );
    }
}
