//! What the Kernel view asks of the python kernel: its environment and its live variables.
//!
//! The question is one expression evaluated by the kernel as a `user_expression` of a silent
//! `execute_request`: a silent request writes nothing to the deck's history and publishes no
//! output, and the expression defines no name in the user's namespace.

use serde_json::{Value, json};

/// The expression the kernel evaluates (its answer is JSON text).
pub const EXPRESSION: &str = include_str!("inspect_expression.script");
/// The name of the expression in the request and of its answer in the reply.
pub const KEY: &str = "inspect";

/// The `kernel_inspect` event for an `execute_reply`'s content: the report the expression
/// returned, or `error` alone when the kernel could not answer.
#[must_use]
pub fn inspect_event(reply: &Value) -> Value {
    let answer = &reply["user_expressions"][KEY];
    let report = answer["data"]["text/plain"].as_str().and_then(unquote);
    let fields = match (reply["status"].as_str(), answer["status"].as_str(), report) {
        (Some("ok"), Some("ok"), Some(text)) => serde_json::from_str::<Value>(&text).ok(),
        _ => None,
    };
    if let Some(Value::Object(mut fields)) = fields {
        fields.insert("ev".into(), "kernel_inspect".into());
        return Value::Object(fields);
    }
    let why = [&answer["evalue"], &reply["evalue"]]
        .into_iter()
        .find_map(Value::as_str)
        .unwrap_or("the kernel did not answer");
    json!({"ev": "kernel_inspect", "error": why})
}

/// The text a Python `repr` of a `str` holds: the kernel answers the JSON text as one.
fn unquote(repr: &str) -> Option<String> {
    let quote = repr.chars().next().filter(|c| matches!(c, '\'' | '"'))?;
    let inner = repr.strip_prefix(quote)?.strip_suffix(quote)?;
    let mut text = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            text.push(c);
            continue;
        }
        match chars.next()? {
            'n' => text.push('\n'),
            'r' => text.push('\r'),
            't' => text.push('\t'),
            'x' => text.push(hex(&mut chars, 2)?),
            'u' => text.push(hex(&mut chars, 4)?),
            'U' => text.push(hex(&mut chars, 8)?),
            other => text.push(other),
        }
    }
    Some(text)
}

/// The character whose code is the next `digits` hexadecimal digits.
fn hex(chars: &mut std::str::Chars<'_>, digits: usize) -> Option<char> {
    let code: String = chars.take(digits).collect();
    char::from_u32(u32::from_str_radix(&code, 16).ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_report_is_the_json_the_kernel_returned_as_a_python_string() {
        let reply = json!({"status": "ok", "user_expressions": {KEY: {
            "status": "ok", "data": {"text/plain": r#"'{"count": 1, "cwd": "/a\\\\b", "note": "é"}'"#}}}});
        let event = inspect_event(&reply);
        assert_eq!(event["ev"], "kernel_inspect");
        assert_eq!(event["count"], 1);
        assert_eq!(event["cwd"], "/a\\b");
    }

    #[test]
    fn a_kernel_that_cannot_answer_gives_the_reason_and_nothing_else() {
        let reply = json!({"status": "ok", "user_expressions": {KEY: {"status": "error", "evalue": "boom"}}});
        assert_eq!(
            inspect_event(&reply),
            json!({"ev": "kernel_inspect", "error": "boom"})
        );
        let silent = inspect_event(&json!({"status": "aborted"}));
        assert_eq!(silent["error"], "the kernel did not answer");
    }
}
