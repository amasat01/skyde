//! The freshness stamp of a URL theme: a hash of what a build reads from the site (the page, the
//! stylesheets it links and the logo it took), so that a later fetch of the same things tells
//! whether the site changed without sampling it again.

use sha2::{Digest, Sha256};

use super::fetch::{Fetcher, MAX_ASSET, MAX_CSS};
use super::{hex, url};

/// The most stylesheets one page is stamped with.
const MAX_SHEETS: usize = 30;

/// The value of attribute `name` in the tag text `tag` (quoted or bare), lower-case name.
fn attribute(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(at) = lower[from..].find(name) {
        let start = from + at;
        let before_ok = lower[..start].ends_with(|c: char| c.is_ascii_whitespace());
        let rest = tag[start + name.len()..].trim_start();
        if before_ok && let Some(value) = rest.strip_prefix('=') {
            let value = value.trim_start();
            return Some(match value.chars().next() {
                Some(quote @ ('"' | '\'')) => value[1..].split(quote).next()?.to_owned(),
                _ => value
                    .split(|c: char| c.is_ascii_whitespace() || c == '>')
                    .next()?
                    .to_owned(),
            });
        }
        from = start + name.len();
    }
    None
}

/// The addresses of the stylesheets `html` links, resolved against `page`, in document order.
fn stylesheets(html: &str, page: &str) -> Vec<String> {
    let lower = html.to_ascii_lowercase();
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(at) = lower[from..].find("<link") {
        let start = from + at;
        let end = lower[start..].find('>').map_or(lower.len(), |e| start + e);
        let tag = &html[start..end];
        let sheet = attribute(tag, "rel")
            .is_some_and(|rel| rel.to_ascii_lowercase().contains("stylesheet"));
        if sheet && let Some(href) = attribute(tag, "href") {
            found.push(url::join(page, &href));
        }
        from = end;
    }
    found.truncate(MAX_SHEETS);
    found
}

/// The stamp of the site at `page`: the hash of its HTML, of every stylesheet it links and of
/// the logo file at `logo` (when that is an http(s) address). `None` when any of them cannot be
/// fetched, so a site that is down or private is never taken for a changed one.
pub(super) async fn site_stamp(
    fetcher: &Fetcher<'_>,
    page: &str,
    logo: Option<&str>,
) -> Option<String> {
    let html = fetcher.fetch(page, MAX_CSS).await?;
    let mut hash = Sha256::new();
    let mut add = |name: &str, bytes: &[u8]| {
        hash.update(name.as_bytes());
        hash.update(bytes.len().to_le_bytes());
        hash.update(bytes);
    };
    add(page, &html);
    for sheet in stylesheets(&String::from_utf8_lossy(&html), page) {
        add(&sheet, &fetcher.fetch(&sheet, MAX_CSS).await?);
    }
    if let Some(logo) = logo.filter(|logo| logo.starts_with("http")) {
        add(logo, &fetcher.fetch(logo, MAX_ASSET).await?);
    }
    Some(hex(&hash.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linked_stylesheets_are_found_in_order_and_resolved() {
        let html = "<link rel=\"icon\" href=\"/i.png\"><LINK HREF='a.css?v=1' REL='stylesheet'>\
                    <link rel=stylesheet href=https://cdn.test/b.css><p>x</p>";
        assert_eq!(
            stylesheets(html, "https://site.test/docs/index.html"),
            ["https://site.test/docs/a.css?v=1", "https://cdn.test/b.css"]
        );
    }
}
