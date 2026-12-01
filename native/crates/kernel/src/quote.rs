//! The Python text of a value, so a value is written into kernel code without being read as code.

use std::fmt::Write;

use serde_json::Value;

/// `text` as a Python string literal, so a value can be written into code without ever being
/// read as code.
#[must_use]
pub fn py_str(text: &str) -> String {
    let quote = if text.contains('\'') && !text.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut literal = String::from(quote);
    for c in text.chars() {
        match c {
            '\\' => literal.push_str("\\\\"),
            '\n' => literal.push_str("\\n"),
            '\r' => literal.push_str("\\r"),
            '\t' => literal.push_str("\\t"),
            c if c == quote => {
                literal.push('\\');
                literal.push(c);
            }
            c if c.is_control() => {
                let _ = write!(literal, "\\x{:02x}", u32::from(c));
            }
            c => literal.push(c),
        }
    }
    literal.push(quote);
    literal
}

/// A control's value (a boolean, a number or text) as Python code; `None` for any other value.
#[must_use]
pub fn py_scalar(value: &Value) -> Option<String> {
    match value {
        Value::Bool(true) => Some("True".into()),
        Value::Bool(false) => Some("False".into()),
        Value::Number(number) => Some(number.to_string()),
        Value::String(text) => Some(py_str(text)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_text_value_becomes_a_python_literal_that_is_never_code() {
        assert_eq!(py_str("a'b"), "\"a'b\"");
        assert_eq!(py_str("a'b\"c"), "'a\\'b\"c'");
        assert_eq!(py_str("x\n\\y\u{1}"), "'x\\n\\\\y\\x01'");
        assert_eq!(py_scalar(&json!(true)).as_deref(), Some("True"));
        assert_eq!(py_scalar(&json!(2.5)).as_deref(), Some("2.5"));
        assert_eq!(py_scalar(&json!(null)), None);
    }
}
