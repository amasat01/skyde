//! The slide markup viewers get, and the service's share calls.
//!
//! The host runs the share process and its LAN listener (`host/share_*`); this module decides what
//! the room may see. A page's `share_state` becomes an allowlisted payload (ints, escaped text and
//! sanitised markup only) before the host feeds it on. Kernel outputs, errors, folders and host
//! names never go through here.

use serde_json::{Value, json};
use skyde_service::Error;

use crate::Ctx;
use crate::markup::{bad_css, clean_html};
use crate::pytext::{self, int_of, is_space, is_word, repr, str_of};

const SHARE_MODES: [&str; 3] = ["remote", "audience", "both"];

/// The presenter's look `{theme, dark, accent}` from a page's `share_state`, or null if malformed.
///
/// The audience page redraws the default slides with it; every member is checked, never relayed.
fn look_of(raw: &Value) -> Value {
    let Some(theme) = raw
        .get("theme")
        .and_then(Value::as_str)
        .filter(|t| matches!(*t, "glass" | "expressive"))
    else {
        return Value::Null;
    };
    let accent = raw.get("accent").and_then(Value::as_str).filter(|a| {
        a.len() == 7 && a.starts_with('#') && a[1..].bytes().all(|b| b.is_ascii_hexdigit())
    });
    json!({"theme": theme, "dark": raw.get("dark") == Some(&Value::Bool(true)), "accent": accent})
}

/// The page's value as text, empty when it has none (null, zero, an empty text or collection).
fn shown(value: &Value) -> String {
    let present = match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64() != Some(0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(members) => !members.is_empty(),
    };
    if present {
        str_of(value)
    } else {
        String::new()
    }
}

/// `text` cut to its first `limit` characters.
fn cut(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

/// A member as a whole number between `low` and `high`.
fn number(state: &Value, key: &str, low: i128, high: i128) -> Result<i128, Error> {
    Ok(int_of(&state[key])?.clamp(low, high))
}

/// The style variables of the page's `vars` text: `--name: value` declarations of the one rule
/// the page writes, minus any that could load something.
fn style_variables(vars: &str) -> String {
    let Some(body) = pytext::strip(vars)
        .strip_prefix("#stage, .pv-frame {")
        .and_then(|rest| rest.strip_suffix('}'))
    else {
        return String::new();
    };
    let chars: Vec<char> = body.chars().collect();
    let mut kept: Vec<String> = Vec::new();
    let mut at = 0;
    while at < chars.len() {
        match declaration_at(&chars, at) {
            Some((name, value, end)) => {
                if !bad_css(&value) {
                    kept.push(format!("{name}:{}", pytext::strip(&value)));
                }
                at = end;
            }
            None => at += 1,
        }
    }
    cut(&kept.join(";"), 8000)
}

/// The `--name: value;` declaration starting at `at`: its name, its value (up to a `;`, `{`, `}`,
/// `<` or `>`) and the position after the `;`.
fn declaration_at(chars: &[char], at: usize) -> Option<(String, String, usize)> {
    if chars[at..].first_chunk::<2>() != Some(&['-', '-']) {
        return None;
    }
    let name_end = (at + 2..chars.len())
        .find(|&p| !(is_word(chars[p]) || chars[p] == '-'))
        .unwrap_or(chars.len());
    if name_end == at + 2 {
        return None;
    }
    let skip_space = |from: usize| {
        (from..chars.len())
            .find(|&p| !is_space(chars[p]))
            .unwrap_or(chars.len())
    };
    let colon = skip_space(name_end);
    if chars.get(colon) != Some(&':') {
        return None;
    }
    let mut value_start = skip_space(colon + 1);
    let ends_value = |c: &char| matches!(c, ';' | '{' | '}' | '<' | '>');
    if chars.get(value_start).is_none_or(ends_value) && value_start > colon + 1 {
        // the value is not empty if one of the spaces is given back to it
        value_start -= 1;
    }
    let value_end = (value_start..chars.len())
        .find(|&p| ends_value(&chars[p]))
        .unwrap_or(chars.len());
    (value_end > value_start && chars.get(value_end) == Some(&';')).then(|| {
        (
            chars[at..name_end].iter().collect(),
            chars[value_start..value_end].iter().collect(),
            value_end + 1,
        )
    })
}

/// The allowlisted payload of a page's `share_state`: ints, escaped text and sanitised markup only.
///
/// # Errors
/// A number member is not a whole number.
pub fn payload(state: &Value) -> Result<Value, Error> {
    Ok(json!({
        "look": look_of(&state["look"]),
        "i": number(state, "i", 0, 9999)?,
        "n": number(state, "n", 0, 9999)?,
        "step": number(state, "step", 0, 999)?,
        "steps": number(state, "steps", 0, 999)?,
        "el": number(state, "el", 0, 10_000_000)?,
        "w": number(state, "w", 100, 8000)?,
        "h": number(state, "h", 100, 8000)?,
        "title": cut(&shown(&state["title"]), 200),
        "notes": cut(&shown(&state["notes"]), 20000),
        "vars": style_variables(&shown(&state["vars"])),
        "html": clean_html(&shown(&state["html"])),
    }))
}

/// `slides/share_start {mode}`: the host (re)starts sharing; `remote`, `audience` or `both`.
///
/// # Errors
/// The mode is none of the three (400), or the host refused.
pub async fn share_start(params: &Value, ctx: &Ctx) -> Result<Value, Error> {
    let mode = &params["mode"];
    if !SHARE_MODES.iter().any(|known| mode.as_str() == Some(known)) {
        return Err(Error::refused(
            format!("unknown sharing mode {}", repr(mode)),
            400,
        ));
    }
    ctx.link
        .request("host/share_start", json!({"mode": mode}))
        .await
}

/// `slides/share_state {i, n, html, ...}`: the visible slide, sanitised, to the host's feed.
///
/// # Errors
/// A number member is not a whole number, or the host refused.
pub async fn share_state(params: &Value, ctx: &Ctx) -> Result<Value, Error> {
    ctx.link
        .request("host/share_feed", json!({"payload": payload(params)?}))
        .await
}

/// `slides/share_revoke {role}`: the host invalidates one role's link at once.
///
/// # Errors
/// The host refused.
pub async fn share_revoke(params: &Value, ctx: &Ctx) -> Result<Value, Error> {
    ctx.link
        .request("host/share_revoke", json!({"role": params["role"]}))
        .await
}

/// `slides/share_stop`: the host ends the share.
///
/// # Errors
/// The host refused.
pub async fn share_stop(ctx: &Ctx) -> Result<Value, Error> {
    ctx.link.request("host/share_stop", json!({})).await
}
