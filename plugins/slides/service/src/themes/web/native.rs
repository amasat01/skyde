//! The site's own CSS and markup, scoped to `.docs-native`: selectors rewritten under the scope
//! root, every `url()` pointed into the theme cache, and the `var()`-valued shorthands the CSSOM
//! lost put back from the stylesheet's source text.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::Path;

use futures::future::BoxFuture;
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::fetch::{Fetcher, MAX_ASSET};
use super::url;

/// File types the native CSS and markup may download into the cache.
const ASSET_EXTENSIONS: [&str; 8] = ["woff2", "woff", "svg", "png", "jpg", "jpeg", "gif", "webp"];

/// `text` split on `sep` outside quotes and parentheses.
pub(super) fn split_top(text: &str, sep: char) -> Vec<String> {
    let (mut out, mut current) = (Vec::new(), String::new());
    let (mut depth, mut quote) = (0_i32, None);
    for ch in text.chars() {
        match quote {
            Some(open) if ch == open => quote = None,
            None if ch == '"' || ch == '\'' => quote = Some(ch),
            None if ch == '(' => depth += 1,
            None if ch == ')' => depth -= 1,
            None if ch == sep && depth == 0 => {
                out.push(std::mem::take(&mut current));
                continue;
            }
            Some(_) | None => {}
        }
        current.push(ch);
    }
    out.push(current);
    out
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The length of one suffix piece at the start of `text`: `[attr]`, `.class` or `:pseudo(...)`.
fn suffix_piece(text: &str) -> Option<usize> {
    let word_run = |from: usize| {
        text[from..]
            .find(|c: char| !(is_word(c) || c == '-'))
            .unwrap_or(text.len() - from)
    };
    match text.chars().next()? {
        '[' => text.find(']').map(|at| at + 1),
        '.' => Some(1 + word_run(1)).filter(|&n| n > 1),
        ':' => {
            let name = 1 + word_run(1);
            if name == 1 {
                return None;
            }
            let arguments = text[name..]
                .strip_prefix('(')
                .and_then(|rest| rest.find(')'))
                .map_or(0, |close| close + 2);
            Some(name + arguments)
        }
        _ => None,
    }
}

/// If `text` starts with one of `heads` followed by suffix pieces: (the pieces, the length used).
fn root_prefix<'a>(text: &'a str, heads: &[&str]) -> Option<(&'a str, usize)> {
    let head = heads.iter().find(|h| text.starts_with(**h))?;
    let mut end = head.len();
    while let Some(piece) = suffix_piece(&text[end..]) {
        end += piece;
    }
    Some((&text[head.len()..end], end))
}

/// One selector list scoped to `.docs-native`: `html`, `:root` and `body` forms become the root
/// itself (their attribute and class suffixes move onto it), everything else is prefixed with
/// `.docs-native `.
pub(super) fn scope_selector(selector: &str) -> String {
    let mut out = Vec::new();
    for part in split_top(selector, ',') {
        let mut rest = part.trim();
        if rest.is_empty() {
            continue;
        }
        let mut suffix = String::new();
        let root = root_prefix(rest, &["html", ":root"]);
        if let Some((pieces, end)) = root {
            suffix.push_str(pieces);
            rest = rest[end..].trim_start();
            rest = rest.strip_prefix('>').map_or(rest, str::trim_start);
        }
        match root_prefix(rest, &["body"]) {
            Some((pieces, end)) => {
                suffix.push_str(pieces);
                rest = rest[end..].trim_start();
            }
            None if root.is_none() => {
                out.push(format!(".docs-native {rest}"));
                continue;
            }
            None => {}
        }
        let tail = if rest.is_empty() {
            String::new()
        } else {
            format!(" {rest}")
        };
        out.push(format!(".docs-native{suffix}{tail}"));
    }
    out.join(", ")
}

/// The `url(...)` that starts at byte `start` of `text`: (the byte after its `)`, the address
/// inside, quoted or not).
fn url_at(text: &str, start: usize) -> Option<(usize, &str)> {
    let inner = text[start + 4..].trim_start();
    let offset = text.len() - inner.len();
    let (value, after) =
        if let Some(quote) = inner.chars().next().filter(|c| matches!(c, '"' | '\'')) {
            let close = inner[1..].find(quote)?;
            (&inner[1..=close], offset + close + 2)
        } else {
            let end = inner.find(|c: char| c == ')' || c == '"' || c == '\'' || c.is_whitespace());
            let end = end.unwrap_or(inner.len());
            (&inner[..end], offset + end)
        };
    let tail = text[after..].trim_start();
    tail.starts_with(')')
        .then(|| (text.len() - tail.len() + 1, value))
}

/// Where each `url(...)` of `text` is: (start, end, the address inside).
fn url_spans(text: &str) -> Vec<(usize, usize, &str)> {
    let mut spans = Vec::new();
    let mut from = 0;
    while let Some(found) = text[from..].find("url(") {
        let start = from + found;
        if let Some((end, value)) = url_at(text, start) {
            spans.push((start, end, value));
            from = end;
        } else {
            from = start + 4;
        }
    }
    spans
}

/// Rewrites CSS and HTML so that every `url()` points into the theme cache; what cannot be
/// downloaded is dropped.
pub(super) struct Native<'a> {
    dir: &'a Path,
    base: &'a str,
    fetcher: &'a Fetcher<'a>,
    cached: HashMap<String, Option<String>>,
    /// How many CSS rules were emitted.
    pub rules: usize,
}

impl<'a> Native<'a> {
    /// A rewriter that caches assets into `dir`; `base` is the theme's asset URL prefix.
    pub fn new(dir: &'a Path, base: &'a str, fetcher: &'a Fetcher<'a>) -> Self {
        Self {
            dir,
            base,
            fetcher,
            cached: HashMap::new(),
            rules: 0,
        }
    }

    /// How many distinct files were downloaded into the cache.
    pub fn assets(&self) -> usize {
        self.cached
            .values()
            .flatten()
            .collect::<std::collections::HashSet<_>>()
            .len()
    }

    /// `base` plus the cached file name of a downloaded URL, or `None`.
    async fn asset(&mut self, address: &str) -> Option<String> {
        if let Some(known) = self.cached.get(address) {
            return known.clone();
        }
        let extension = url::extension(address);
        let data = if ASSET_EXTENSIONS.contains(&extension.as_str()) {
            self.fetcher.fetch(address, MAX_ASSET).await
        } else {
            None
        };
        let name = data.and_then(|bytes| {
            let digest = Sha256::digest(address.as_bytes());
            let name = format!("n{}.{extension}", super::hex(&digest[..5]));
            std::fs::write(self.dir.join(&name), bytes)
                .ok()
                .map(|()| format!("{}{name}", self.base))
        });
        self.cached.insert(address.to_owned(), name.clone());
        name
    }

    /// `text` with every `url()` rewritten; `None` when any could not be fetched (`data:` and
    /// `#fragment` addresses stay).
    async fn urls(&mut self, text: &str, base_url: &str) -> Option<String> {
        let (mut out, mut last, mut failed) = (String::new(), 0, false);
        for (start, end, raw) in url_spans(text) {
            out.push_str(&text[last..start]);
            last = end;
            if raw.starts_with("data:") || raw.starts_with('#') || raw.is_empty() {
                out.push_str(&text[start..end]);
            } else if let Some(new) = self.asset(&url::join(base_url, raw)).await {
                let _ = write!(out, "url(\"{new}\")");
            } else {
                failed = true;
                out.push_str(&text[start..end]);
            }
        }
        out.push_str(&text[last..]);
        (!failed).then_some(out)
    }

    /// A declaration block with the undownloadable `url()`s removed; a font `src` loses only the
    /// bad entries.
    async fn body(&mut self, body: &str, base_url: &str) -> String {
        let mut keep = Vec::new();
        for declaration in split_top(body, ';') {
            if declaration.trim().is_empty() {
                continue;
            }
            let (name, value) = declaration.split_once(':').unwrap_or((&declaration, ""));
            if name.trim() == "src" {
                let mut entries = Vec::new();
                for entry in split_top(value, ',') {
                    entries.extend(self.urls(&entry, base_url).await.filter(|e| !e.is_empty()));
                }
                if !entries.is_empty() {
                    keep.push(format!("src:{}", entries.join(",")));
                }
            } else if let Some(new) = self.urls(&declaration, base_url).await {
                keep.push(new.trim().to_owned());
            }
        }
        keep.join(";")
    }

    /// The CSS text of dumped CSSOM rules, scoped and with the urls rewritten.
    pub fn emit<'b>(&'b mut self, rules: &'b [Value], base_url: &'b str) -> BoxFuture<'b, String> {
        Box::pin(async move {
            let mut out = String::new();
            for rule in rules {
                let text = |key: &str| rule[key].as_str().unwrap_or_default();
                match text("k") {
                    "s" => {
                        let selector = scope_selector(text("sel"));
                        let body = self.body(text("body"), base_url).await;
                        if !selector.is_empty() && !body.is_empty() {
                            let _ = write!(out, "{selector}{{{body}}}");
                            self.rules += 1;
                        }
                    }
                    "f" => {
                        let body = self.body(text("body"), base_url).await;
                        if body.contains("src:") {
                            let _ = write!(out, "@font-face{{{body}}}");
                            self.rules += 1;
                        }
                    }
                    "t" => {
                        if let Some(rule_text) = self
                            .urls(text("text"), base_url)
                            .await
                            .filter(|t| !t.is_empty())
                        {
                            out.push_str(&rule_text);
                            self.rules += 1;
                        }
                    }
                    _ if rule["head"]
                        .as_str()
                        .and_then(|head| head.strip_prefix("@media"))
                        .is_some_and(print_only) => {}
                    _ => {
                        let inner_rules = rule["rules"].as_array().map_or(&[][..], Vec::as_slice);
                        let inner = self.emit(inner_rules, base_url).await;
                        if !inner.is_empty() {
                            match rule["head"].as_str().filter(|h| !h.is_empty()) {
                                Some(head) => {
                                    let _ = write!(out, "{head}{{{inner}}}");
                                }
                                None => out.push_str(&inner),
                            }
                        }
                    }
                }
            }
            out
        })
    }

    /// Snapshot HTML with `src`/`href` url attributes rewritten into the cache; an attribute that
    /// is not downloadable is dropped, and so are comments.
    pub async fn html(&mut self, text: &str) -> String {
        let text = strip_comments(text);
        let (mut out, mut last) = (String::new(), 0);
        for (start, end, name, address) in attributes(&text) {
            out.push_str(&text[last..start]);
            last = end;
            let local = ["http:", "https:", "file:"]
                .iter()
                .any(|s| address.starts_with(s));
            let new = if local {
                self.asset(address).await
            } else {
                None
            };
            if let Some(new) = new {
                let _ = write!(out, " {name}=\"{new}\"");
            }
        }
        out.push_str(&text[last..]);
        out
    }
}

/// `text` without its `<!-- ... -->` comments.
fn strip_comments(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(open) = rest.find("<!--") {
        let Some(close) = rest[open + 4..].find("-->") else {
            break;
        };
        out.push_str(&rest[..open]);
        rest = &rest[open + 4 + close + 3..];
    }
    out.push_str(rest);
    out
}

/// The ` src="..."`, ` href="..."` and ` xlink:href="..."` attributes of `text` whose value is an
/// http(s) or file URL: (start, end, name, value); `start` is the whitespace before the name.
fn attributes(text: &str) -> Vec<(usize, usize, &'static str, &str)> {
    let mut found = Vec::new();
    let mut at = 0;
    while at < text.len() {
        let Some(ch) = text[at..].chars().next() else {
            break;
        };
        let step = ch.len_utf8();
        if ch.is_whitespace() {
            let rest = &text[at + step..];
            let named = ["src", "href", "xlink:href"].into_iter().find_map(|name| {
                rest.strip_prefix(name)?
                    .strip_prefix("=\"")
                    .map(|v| (name, v))
            });
            if let Some((name, value)) = named
                && ["http:", "https:", "file:"]
                    .iter()
                    .any(|s| value.starts_with(s))
                && let Some(close) = value.find('"')
            {
                let end = text.len() - value.len() + close + 1;
                found.push((at, end, name, &value[..close]));
                at = end;
                continue;
            }
        }
        at += step;
    }
    found
}

/// The selector with whitespace and quotes removed, lower case, `::` written `:`: the key that
/// matches CSSOM rules to source rules.
fn normalised(selector: &str) -> String {
    let kept: String = selector
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '"' && *c != '\'')
        .collect();
    kept.to_lowercase().replace("::", ":")
}

/// `{normalised selector: {property: value}}` for the `var()`-valued declarations of a
/// stylesheet's source text. Only the source counts (comments stripped; style rules inside
/// `@media`/`@supports`/`@layer`/`@container` included, other at-rules skipped). A property
/// declared with two different values under one selector is ambiguous and left out (`None`).
pub(super) fn source_shorthands(text: &str) -> HashMap<String, HashMap<String, Option<String>>> {
    let mut out = HashMap::new();
    walk(&strip_css_comments(text), &mut out);
    out
}

/// True when the media query list `media` matches only when printing (`print`, `only print`,
/// `print and (...)`, each query of a list so): a slide is always drawn in the screen look, and
/// a docs theme's print rules hide or restyle its content (its first heading, for one).
pub fn print_only(media: &str) -> bool {
    let queries: Vec<String> = media.split(',').map(|q| q.trim().to_lowercase()).collect();
    queries.iter().all(|query| {
        let query = query.strip_prefix("only ").unwrap_or(query);
        query == "print" || query.starts_with("print and ")
    })
}

fn strip_css_comments(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(open) = rest.find("/*") {
        let Some(close) = rest[open + 2..].find("*/") else {
            break;
        };
        out.push_str(&rest[..open]);
        rest = &rest[open + 2 + close + 2..];
    }
    out.push_str(rest);
    out
}

fn walk(css: &str, out: &mut HashMap<String, HashMap<String, Option<String>>>) {
    let mut at = 0;
    while let Some(open) = css[at..].find('{').map(|i| i + at) {
        let (mut end, mut depth) = (open + 1, 1);
        for (i, c) in css[open + 1..].char_indices() {
            depth += i32::from(c == '{') - i32::from(c == '}');
            end = open + 1 + i + 1;
            if depth == 0 {
                break;
            }
        }
        let head = css[at..open].trim();
        let block = &css[open + 1..end.saturating_sub(1).max(open + 1)];
        if ["@media", "@supports", "@layer", "@container"]
            .iter()
            .any(|a| head.starts_with(a))
        {
            walk(block, out);
        } else if !head.starts_with('@') && !block.contains('{') {
            let found: &mut HashMap<String, Option<String>> =
                out.entry(normalised(head)).or_default();
            for declaration in split_top(block, ';') {
                let (name, value) = declaration.split_once(':').unwrap_or((&declaration, ""));
                let (name, value) = (name.trim().to_lowercase(), value.trim());
                let property =
                    !name.is_empty() && name.chars().all(|c| c.is_ascii_lowercase() || c == '-');
                if value.contains("var(") && property {
                    let same = found
                        .get(&name)
                        .is_none_or(|old| old.as_deref() == Some(value));
                    found.insert(name, same.then(|| value.to_owned()));
                }
            }
        }
        at = end;
    }
}

/// True when the declaration block `body` already declares `property`.
fn declares(body: &str, property: &str) -> bool {
    body.split(';').any(|part| {
        part.trim_start()
            .strip_prefix(property)
            .is_some_and(|rest| rest.trim_start().starts_with(':'))
    })
}

/// Put back the `var()`-valued shorthands the CSSOM lost (rules flagged `lost`): the shorthand
/// goes FIRST in the rule body, as in the source order, and only when the body lacks that
/// property (a longhand such as `line-height` may remain).
pub(super) fn restore_shorthands(
    rules: &mut [Value],
    source: &HashMap<String, HashMap<String, Option<String>>>,
) {
    for rule in rules {
        if rule["k"] == "g" {
            if let Some(inner) = rule["rules"].as_array_mut() {
                restore_shorthands(inner, source);
            }
        } else if rule["k"] == "s" && rule["lost"] == true {
            let key = normalised(rule["sel"].as_str().unwrap_or_default());
            let mut body = rule["body"].as_str().unwrap_or_default().to_owned();
            let mut names: Vec<_> = source.get(&key).into_iter().flatten().collect();
            names.sort_by_key(|(name, _)| name.as_str());
            for (name, value) in names {
                if let Some(value) = value
                    && !declares(&body, name)
                {
                    body = format!("{name}: {value}; {body}");
                }
            }
            rule["body"] = Value::String(body);
        }
    }
}

/// True when any rule of the dump lost a `var()`-valued shorthand to the CSSOM.
pub(super) fn has_lost(rules: &[Value]) -> bool {
    rules.iter().any(|rule| {
        if rule["k"] == "g" {
            has_lost(rule["rules"].as_array().map_or(&[][..], Vec::as_slice))
        } else {
            rule["lost"] == true
        }
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap is the test's failure")]

    use super::*;

    fn selector_heads(css: &str) -> Vec<String> {
        // the selector preludes of every style rule, also inside conditional at-rules
        let mut heads = Vec::new();
        walk_heads(css, &mut heads);
        heads
    }

    fn walk_heads(css: &str, heads: &mut Vec<String>) {
        let mut at = 0;
        while let Some(open) = css[at..].find('{').map(|i| i + at) {
            let mut depth = 0;
            let mut end = open;
            for (i, c) in css[open..].char_indices() {
                depth += i32::from(c == '{') - i32::from(c == '}');
                end = open + i + 1;
                if depth == 0 {
                    break;
                }
            }
            let head = css[at..open].trim();
            if ["@media", "@supports", "@layer", "@container"]
                .iter()
                .any(|a| head.starts_with(a))
            {
                walk_heads(&css[open + 1..end - 1], heads);
            } else {
                heads.push(head.to_owned());
            }
            at = end;
        }
    }

    #[test]
    fn docs_selectors_are_scoped_under_the_native_root() {
        let scope = scope_selector;
        assert_eq!(scope("p, .a > b"), ".docs-native p, .docs-native .a > b");
        assert_eq!(scope("html"), ".docs-native");
        assert_eq!(scope(":root"), ".docs-native");
        assert_eq!(scope("body"), ".docs-native");
        assert_eq!(
            scope("html[data-theme=dark] .x"),
            ".docs-native[data-theme=dark] .x"
        );
        assert_eq!(
            scope("html[data-mode=dark] body.dark > div"),
            ".docs-native[data-mode=dark].dark > div"
        );
        assert_eq!(scope("body .pst, *"), ".docs-native .pst, .docs-native *");
        assert_eq!(scope("html, .keep"), ".docs-native, .docs-native .keep");
    }

    #[test]
    fn css_shorthand_variables_are_read_from_the_source_text() {
        let got = source_shorthands(
            "/* c */.a{x:1} @media (a){.x::after{font:var(--fa);font-weight:900}} \
             .y{font:var(--a)}.y{font:var(--b)}",
        );
        assert_eq!(
            got[".x:after"],
            HashMap::from([("font".to_owned(), Some("var(--fa)".to_owned()))])
        );
        assert_eq!(got[".y"], HashMap::from([("font".to_owned(), None)]));
        assert!(got[".a"].is_empty());
    }

    #[test]
    fn a_shorthand_lost_by_the_cssom_goes_back_first_and_only_where_it_is_missing() {
        let source = source_shorthands(
            ".x::after{font:var(--fa);font-weight:900} .w:after{color:red;font:var(--fa);line-height:inherit}",
        );
        let mut rules = vec![
            serde_json::json!({"k": "s", "sel": ".x::after", "body": "font-weight: 900;", "lost": true}),
            serde_json::json!({"k": "g", "rules": [{"k": "s", "sel": ".w:after", "body": "color: red; line-height: inherit;", "lost": true},
                {"k": "s", "sel": ".x::after", "body": "font: 1px a;", "lost": true}]}),
        ];
        assert!(has_lost(&rules));
        restore_shorthands(&mut rules, &source);
        assert_eq!(rules[0]["body"], "font: var(--fa); font-weight: 900;");
        assert_eq!(
            rules[1]["rules"][0]["body"],
            "font: var(--fa); color: red; line-height: inherit;"
        );
        assert_eq!(
            rules[1]["rules"][1]["body"], "font: 1px a;",
            "a body that has it is left alone"
        );
    }

    #[test]
    fn urls_are_found_quoted_or_not_and_split_on_top_level_separators() {
        let text = "a url( 'x y.png' ) b url(\"q\") c url(z.woff2) d url(";
        let found: Vec<&str> = url_spans(text).iter().map(|s| s.2).collect();
        assert_eq!(found, ["x y.png", "q", "z.woff2"]);
        assert_eq!(
            split_top("a(b,c),\"d,e\",f", ','),
            ["a(b,c)", "\"d,e\"", "f"]
        );
        assert_eq!(selector_heads("p{a:b} @media (x){.q{c:d}}"), ["p", ".q"]);
    }

    #[tokio::test]
    async fn css_urls_are_cached_and_a_declaration_with_a_lost_one_is_dropped() {
        use super::super::fetch::{Got, tests::Canned};
        let dir = std::env::temp_dir().join(format!("skyde-native-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let got = |text: &str| Got {
            status: 200,
            location: None,
            body: text.as_bytes().to_vec(),
        };
        let canned = Canned(vec![
            ("h.example/dir/f.woff2", got("font")),
            ("h.example/dir/i.png", got("png")),
        ]);
        let fetcher = Fetcher::new(&canned, true);
        let mut native = Native::new(&dir, "/theme/k/", &fetcher);
        let rules = serde_json::json!([
            {"k": "f", "body": "font-family: F; src: url(f.woff2) format(\"woff2\"), url(gone.ttf)"},
            {"k": "s", "sel": "html .x", "body": "background: url(\"i.png\") red; color: blue"},
            {"k": "s", "sel": "p", "body": "background: url(missing.gif)"},
            {"k": "g", "head": "@media (a)", "rules": [{"k": "s", "sel": "a", "body": "b: url(data:x)"}]},
            {"k": "g", "head": "@media print", "rules": [{"k": "s", "sel": "h1", "body": "display: none"}]},
            {"k": "t", "text": "@keyframes k{from{a:url(i.png)}}"},
        ]);
        let css = native
            .emit(rules.as_array().unwrap(), "https://h.example/dir/page.html")
            .await;
        let cached = std::fs::read_dir(&dir).unwrap().count();
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(
            css.starts_with("@font-face{font-family: F;src: url(\"/theme/k/n"),
            "{css}"
        );
        assert!(
            css.contains(".docs-native .x{background: url(\"/theme/k/n")
                && css.contains("color: blue")
        );
        // a rule whose only declaration lost its url is not emitted at all
        assert!(!css.contains("missing") && !css.contains("gone"));
        assert!(css.contains("@media (a){.docs-native a{b: url(data:x)}}"));
        // print-only rules are not imported: a slide is drawn in the screen look
        assert!(!css.contains("print") && !css.contains("h1"), "{css}");
        assert_eq!((native.rules, native.assets(), cached), (4, 2, 2));
    }

    #[test]
    fn only_a_query_list_that_matches_nothing_but_print_is_print_only() {
        for media in [
            "print",
            " only print",
            "print and (orientation: landscape)",
            "PRINT, print",
        ] {
            assert!(print_only(media), "{media}");
        }
        for media in [
            "screen",
            "all",
            "print, screen",
            "(min-width: 600px)",
            "not print",
        ] {
            assert!(!print_only(media), "{media}");
        }
    }

    #[test]
    fn html_attributes_are_found_and_comments_removed() {
        let html = "<!-- c --><img src=\"https://h/a.png\" alt=\"x\"> <a href=\"/rel\">";
        assert_eq!(
            strip_comments(html),
            "<img src=\"https://h/a.png\" alt=\"x\"> <a href=\"/rel\">"
        );
        let stripped = strip_comments(html);
        let found = attributes(&stripped);
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].2, found[0].3), ("src", "https://h/a.png"));
    }
}
