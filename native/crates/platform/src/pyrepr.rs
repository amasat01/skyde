//! JSON values and strings as Python prints them.
//!
//! Manifest refusals quote the offending value, and the trust file keeps keys that the Python
//! host wrote; both must stay character for character what a Python `repr` and `json.dumps`
//! give, so that one message and one trust list serve both hosts.

use std::fmt::Write;

use serde_json::Value;

/// `value` as Python's `repr` shows the JSON value it would load as (`None`, `True`, `'text'`).
pub(crate) fn repr(value: &Value) -> String {
    match value {
        Value::Null => "None".to_owned(),
        Value::Bool(true) => "True".to_owned(),
        Value::Bool(false) => "False".to_owned(),
        Value::Number(number) => number.to_string(),
        Value::String(text) => repr_str(text),
        Value::Array(items) => {
            let items: Vec<String> = items.iter().map(repr).collect();
            format!("[{}]", items.join(", "))
        }
        Value::Object(members) => {
            let members: Vec<String> = members
                .iter()
                .map(|(key, member)| format!("{}: {}", repr_str(key), repr(member)))
                .collect();
            format!("{{{}}}", members.join(", "))
        }
    }
}

/// `text` as Python's `repr` quotes it: single quotes unless the text holds a single quote and
/// no double quote.
pub(crate) fn repr_str(text: &str) -> String {
    let quote = if text.contains('\'') && !text.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut quoted = String::from(quote);
    for character in text.chars() {
        match character {
            '\\' => quoted.push_str("\\\\"),
            '\n' => quoted.push_str("\\n"),
            '\r' => quoted.push_str("\\r"),
            '\t' => quoted.push_str("\\t"),
            other if other == quote => {
                quoted.push('\\');
                quoted.push(other);
            }
            other => quoted.push(other),
        }
    }
    quoted.push(quote);
    quoted
}

/// `text` as a JSON string the way Python's `json.dumps` writes it: every non-ASCII character
/// as `\uXXXX` (a surrogate pair above the first plane).
pub(crate) fn json_string(text: &str) -> String {
    let mut quoted = String::from('"');
    for character in text.chars() {
        match character {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            '\n' => quoted.push_str("\\n"),
            '\r' => quoted.push_str("\\r"),
            '\t' => quoted.push_str("\\t"),
            '\u{8}' => quoted.push_str("\\b"),
            '\u{c}' => quoted.push_str("\\f"),
            ' '..='~' => quoted.push(character),
            other => {
                let mut units = [0u16; 2];
                for unit in other.encode_utf16(&mut units) {
                    // writing to a String cannot fail
                    let _ = write!(quoted, "\\u{unit:04x}");
                }
            }
        }
    }
    quoted.push('"');
    quoted
}

/// `value` as Python's `json.dumps` writes it: `", "` and `": "` separators, ASCII only.
pub(crate) fn dumps(value: &Value) -> String {
    match value {
        Value::String(text) => json_string(text),
        Value::Array(items) => {
            let items: Vec<String> = items.iter().map(dumps).collect();
            format!("[{}]", items.join(", "))
        }
        Value::Object(members) => {
            let members: Vec<String> = members
                .iter()
                .map(|(key, member)| format!("{}: {}", json_string(key), dumps(member)))
                .collect();
            format!("{{{}}}", members.join(", "))
        }
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn values_print_as_python_reprs_them() {
        assert_eq!(repr(&json!(null)), "None");
        assert_eq!(repr(&json!([true, "a", 7])), "[True, 'a', 7]");
        assert_eq!(repr(&json!("it's")), "\"it's\"");
        assert_eq!(repr(&json!({"k": "v"})), "{'k': 'v'}");
    }

    #[test]
    fn dumps_separates_with_a_space_as_python_does() {
        assert_eq!(
            dumps(&json!({"a": [1, "é"], "b": null})),
            r#"{"a": [1, "\u00e9"], "b": null}"#
        );
    }

    #[test]
    fn a_json_string_is_ascii_with_python_escapes() {
        assert_eq!(json_string("a\"b\\\n"), r#""a\"b\\\n""#);
        assert_eq!(json_string("é"), "\"\\u00e9\"");
        assert_eq!(json_string("😀"), "\"\\ud83d\\ude00\"");
    }
}
