//! The text forms the deck files and the messages of the service have always had: what counts as
//! white space or a word character, a value shown as a message names it, and the JSON a deck's
//! sidecar files are written in (ASCII only, one separator style).

use std::fmt::Write as _;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::Value;
use skyde_service::Error;

/// White space as a text reader counts it: Unicode white space and the four separators U+001C to
/// U+001F.
#[must_use]
pub fn is_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

/// A word character: a letter, a digit or an underscore.
#[must_use]
pub fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// `text` without the white space at both ends.
#[must_use]
pub fn strip(text: &str) -> &str {
    text.trim_matches(is_space)
}

/// The lines of `text`, split at every line boundary a text reader knows: `\n`, `\r\n`, `\r`,
/// vertical tab, form feed, the separators U+001C to U+001E, U+0085, U+2028 and U+2029.
#[must_use]
pub fn splitlines(text: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        if !matches!(
            c,
            '\n' | '\r' | '\u{b}' | '\u{c}' | '\u{1c}'
                ..='\u{1e}' | '\u{85}' | '\u{2028}' | '\u{2029}'
        ) {
            continue;
        }
        lines.push(&text[start..at]);
        start = at + c.len_utf8();
        if c == '\r' && chars.next_if(|&(_, next)| next == '\n').is_some() {
            start += 1;
        }
    }
    if start < text.len() {
        lines.push(&text[start..]);
    }
    lines
}

/// The bytes of base64 `text`, as a lenient reader decodes it: characters outside the alphabet
/// are skipped, the padding must be right.
///
/// # Errors
/// The padding is wrong; the message names it.
pub fn b64decode(text: &str) -> Result<Vec<u8>, Error> {
    let alphabet: String = text
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '='))
        .collect();
    STANDARD
        .decode(alphabet)
        .map_err(|_| Error::Internal("binascii.Error: Incorrect padding".into()))
}

/// The request member `key`, or the defect a missing one is.
///
/// # Errors
/// The member is absent.
pub fn member<'a>(params: &'a Value, key: &str) -> Result<&'a Value, Error> {
    params
        .get(key)
        .ok_or_else(|| Error::Internal(format!("KeyError({})", repr(&Value::from(key)))))
}

/// `value` as a text, or the defect that a non-text is.
///
/// # Errors
/// `value` is not a string.
pub fn string(value: &Value) -> Result<&str, Error> {
    value
        .as_str()
        .ok_or_else(|| Error::Internal(format!("TypeError: {} is not a string", repr(value))))
}

/// The text `value` is shown as in a message: a string as itself, everything else as `repr`.
#[must_use]
pub fn str_of(value: &Value) -> String {
    value.as_str().map_or_else(|| repr(value), str::to_owned)
}

/// A value as a programmer would write it: `'text'`, `None`, `True`, `[1, 2]`, `{'a': 1}`.
#[must_use]
pub fn repr(value: &Value) -> String {
    match value {
        Value::Null => "None".to_owned(),
        Value::Bool(true) => "True".to_owned(),
        Value::Bool(false) => "False".to_owned(),
        Value::Number(number) => number
            .as_f64()
            .filter(|_| number.is_f64())
            .map_or_else(|| number.to_string(), float_text),
        Value::String(text) => quoted(text),
        Value::Array(items) => {
            format!(
                "[{}]",
                items.iter().map(repr).collect::<Vec<_>>().join(", ")
            )
        }
        Value::Object(members) => format!(
            "{{{}}}",
            members
                .iter()
                .map(|(key, item)| format!("{}: {}", quoted(key), repr(item)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

/// `text` in quotes, single ones unless it holds a single quote and no double one.
#[must_use]
pub fn quoted(text: &str) -> String {
    let quote = if text.contains('\'') && !text.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::from(quote);
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if c.is_control() => {
                let _ = write!(out, "\\x{:02x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

/// A float as its shortest text that reads back the same, with at least one decimal or an
/// exponent of a sign and two digits (`1.0`, `1e-05`, `1e+16`).
fn float_text(number: f64) -> String {
    let shown = format!("{number:?}");
    let Some((mantissa, exponent)) = shown.split_once('e') else {
        return shown;
    };
    let (sign, digits) = exponent
        .strip_prefix('-')
        .map_or(("+", exponent), |d| ("-", d));
    format!("{mantissa}e{sign}{digits:0>2}")
}

/// The whole number `value` stands for: a number cut at the point, a bool as 0 or 1, a text of
/// digits, and 0 for what is empty or null.
///
/// # Errors
/// The value is no whole number.
#[allow(
    clippy::cast_possible_truncation,
    reason = "a float is cut at the point, and `as` saturates the ones beyond the range"
)]
pub fn int_of(value: &Value) -> Result<i128, Error> {
    let defect =
        |kind: &str, detail: String| Error::Internal(format!("{kind}({})", quoted(&detail)));
    match value {
        Value::Null => Ok(0),
        Value::Bool(flag) => Ok(i128::from(*flag)),
        Value::Number(number) => number
            .as_i64()
            .map(i128::from)
            .or_else(|| number.as_u64().map(i128::from))
            // a float is cut at the point; `as` saturates the ones beyond the range
            .or_else(|| number.as_f64().filter(|f| f.is_finite()).map(|f| f as i128))
            .ok_or_else(|| defect("ValueError", "cannot convert float NaN or infinity".into())),
        Value::String(text) if text.is_empty() => Ok(0),
        Value::String(text) => strip(text).parse().map_err(|_| {
            defect(
                "ValueError",
                format!("invalid literal for int() with base 10: {}", quoted(text)),
            )
        }),
        Value::Array(items) if items.is_empty() => Ok(0),
        Value::Object(members) if members.is_empty() => Ok(0),
        other => Err(defect(
            "TypeError",
            format!(
                "int() argument must be a string or a number, not {}",
                repr(other)
            ),
        )),
    }
}

/// `value` as JSON text of the sidecar files: object keys in order, `", "` and `": "` between
/// members (or a new line and `indent` spaces per level when `indent` is given), non-ASCII
/// characters written as `\uXXXX`.
#[must_use]
pub fn dumps(value: &Value, indent: Option<usize>) -> String {
    let mut out = String::new();
    write_json(&mut out, value, indent, 0);
    out
}

fn write_json(out: &mut String, value: &Value, indent: Option<usize>, depth: usize) {
    let (open, close, items): (char, char, Vec<(Option<&str>, &Value)>) = match value {
        Value::Array(items) => ('[', ']', items.iter().map(|item| (None, item)).collect()),
        Value::Object(members) => (
            '{',
            '}',
            members
                .iter()
                .map(|(key, item)| (Some(key.as_str()), item))
                .collect(),
        ),
        Value::String(text) => return write_string(out, text),
        Value::Number(number) if number.is_f64() => {
            out.push_str(&number.as_f64().map_or_else(String::new, float_text));
            return;
        }
        scalar => {
            out.push_str(&scalar.to_string());
            return;
        }
    };
    if items.is_empty() {
        out.push(open);
        out.push(close);
        return;
    }
    out.push(open);
    let line = |out: &mut String, level: usize| {
        if let Some(width) = indent {
            out.push('\n');
            out.push_str(&" ".repeat(width * level));
        }
    };
    for (index, (key, item)) in items.iter().enumerate() {
        if index > 0 {
            out.push_str(if indent.is_some() { "," } else { ", " });
        }
        line(out, depth + 1);
        if let Some(key) = key {
            write_string(out, key);
            out.push_str(": ");
        }
        write_json(out, item, indent, depth + 1);
    }
    line(out, depth);
    out.push(close);
}

fn write_string(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            ' '..='~' => out.push(c),
            c => {
                let mut units = [0u16; 2];
                for unit in c.encode_utf16(&mut units) {
                    let _ = write!(out, "\\u{unit:04x}");
                }
            }
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn json_text_is_ascii_with_the_separators_the_sidecars_always_had() {
        let value = json!({"a": [1, 2.0, "\u{e9}\u{1f600}"], "b": {}, "c": null});
        assert_eq!(
            dumps(&value, None),
            r#"{"a": [1, 2.0, "\u00e9\ud83d\ude00"], "b": {}, "c": null}"#
        );
        assert_eq!(
            dumps(&json!({"a": [1], "b": []}), Some(1)),
            "{\n \"a\": [\n  1\n ],\n \"b\": []\n}"
        );
    }

    #[test]
    fn floats_and_quotes_read_as_they_are_written_in_messages() {
        assert_eq!(
            repr(&json!([1e16, 1e-5, 0.5, "it's", "a\"b'c"])),
            "[1e+16, 1e-05, 0.5, \"it's\", 'a\"b\\'c']"
        );
        assert_eq!(
            repr(&json!({"k": null, "t": true})),
            "{'k': None, 't': True}"
        );
    }

    #[test]
    fn lines_split_at_every_boundary_and_a_final_one_adds_no_empty_line() {
        assert_eq!(splitlines("a\r\nb\rc\u{85}d\n"), ["a", "b", "c", "d"]);
        assert_eq!(splitlines("a\n\nb"), ["a", "", "b"]);
    }

    #[test]
    fn whole_numbers_are_read_from_numbers_texts_and_empty_values() {
        assert_eq!(int_of(&json!("7")).ok(), Some(7));
        assert_eq!(int_of(&json!(7.9)).ok(), Some(7));
        assert_eq!(int_of(&json!(null)).ok(), Some(0));
        assert!(int_of(&json!("x")).is_err() && int_of(&json!([1])).is_err());
    }

    #[test]
    fn base64_skips_what_is_not_in_its_alphabet() {
        assert_eq!(b64decode("aGk=\n").ok(), Some(b"hi".to_vec()));
        assert!(b64decode("aGk").is_err());
    }
}
