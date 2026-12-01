//! The URL handling the importer needs: resolving a reference against a base, the path of a URL
//! and percent-decoding.

/// The parts of a URL: (scheme, authority, path, query).
struct Parts<'a> {
    scheme: Option<&'a str>,
    authority: Option<&'a str>,
    path: &'a str,
    query: Option<&'a str>,
}

fn split(url: &str) -> Parts<'_> {
    let url = url.split_once('#').map_or(url, |(before, _)| before);
    let (rest, query) = match url.split_once('?') {
        Some((rest, query)) => (rest, Some(query)),
        None => (url, None),
    };
    let scheme_end = rest.find(':').filter(|&at| {
        rest[..at]
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic())
            && rest[..at]
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    });
    let (scheme, rest) = scheme_end.map_or((None, rest), |at| (Some(&rest[..at]), &rest[at + 1..]));
    match rest.strip_prefix("//") {
        Some(after) => {
            let end = after.find('/').unwrap_or(after.len());
            Parts {
                scheme,
                authority: Some(&after[..end]),
                path: &after[end..],
                query,
            }
        }
        None => Parts {
            scheme,
            authority: None,
            path: rest,
            query,
        },
    }
}

/// The path of `url` (percent-encoded, without query or fragment).
#[must_use]
pub fn path_of(url: &str) -> &str {
    split(url).path
}

/// The scheme of `url`, lower case, if it has one.
#[must_use]
pub fn scheme_of(url: &str) -> Option<String> {
    split(url).scheme.map(str::to_ascii_lowercase)
}

/// The text after the last dot of the path of `url`, lower case (the whole path when it has no
/// dot).
#[must_use]
pub fn extension(url: &str) -> String {
    let path = path_of(url);
    path.rsplit_once('.')
        .map_or(path, |(_, ext)| ext)
        .to_ascii_lowercase()
}

/// `reference` resolved against `base` (RFC 3986), as a browser or `urllib.parse.urljoin` does.
#[must_use]
pub fn join(base: &str, reference: &str) -> String {
    let reference_parts = split(reference);
    if reference_parts.scheme.is_some() {
        return reference.to_owned();
    }
    let base = split(base);
    let scheme = base.scheme.map_or(String::new(), |s| format!("{s}:"));
    let fragment = reference
        .split_once('#')
        .map_or(String::new(), |(_, f)| format!("#{f}"));
    let query = |q: Option<&str>| q.map_or(String::new(), |q| format!("?{q}"));
    if let Some(authority) = reference_parts.authority {
        let path = remove_dots(reference_parts.path);
        return format!(
            "{scheme}//{authority}{path}{}{fragment}",
            query(reference_parts.query)
        );
    }
    let authority = base.authority.map_or(String::new(), |a| format!("//{a}"));
    let (path, q) = if reference_parts.path.is_empty() {
        let q = reference_parts.query.or(base.query);
        (base.path.to_owned(), q)
    } else if reference_parts.path.starts_with('/') {
        (remove_dots(reference_parts.path), reference_parts.query)
    } else {
        let directory = &base.path[..base.path.rfind('/').map_or(0, |at| at + 1)];
        let merged = if base.authority.is_some() && base.path.is_empty() {
            format!("/{}", reference_parts.path)
        } else {
            format!("{directory}{}", reference_parts.path)
        };
        (remove_dots(&merged), reference_parts.query)
    };
    format!("{scheme}{authority}{path}{}{fragment}", query(q))
}

/// `path` with its `.` and `..` segments resolved.
fn remove_dots(path: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    let segments: Vec<&str> = path.split('/').collect();
    for (at, segment) in segments.iter().enumerate() {
        let last = at + 1 == segments.len();
        match *segment {
            "." => {
                if last {
                    out.push("");
                }
            }
            ".." => {
                if out.len() > 1 {
                    out.pop();
                }
                if last {
                    out.push("");
                }
            }
            other => out.push(other),
        }
    }
    out.join("/")
}

/// `text` with its `%XX` escapes decoded (invalid ones kept as written).
#[must_use]
pub fn unquote(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let escaped = (bytes[at] == b'%')
            .then(|| bytes.get(at + 1..at + 3))
            .flatten()
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        if let Some(byte) = escaped {
            out.push(byte);
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reference_is_resolved_against_its_base_as_urljoin_does() {
        let base = "https://docs.example/a/b/page.html?q=1";
        for (reference, expected) in [
            ("c.css", "https://docs.example/a/b/c.css"),
            ("../c.css", "https://docs.example/a/c.css"),
            ("./x/../c.css", "https://docs.example/a/b/c.css"),
            ("/root.css", "https://docs.example/root.css"),
            ("//cdn.example/f.woff2", "https://cdn.example/f.woff2"),
            ("https://o.example/z", "https://o.example/z"),
            ("?q=2", "https://docs.example/a/b/page.html?q=2"),
            ("../../../../far.css", "https://docs.example/far.css"),
        ] {
            assert_eq!(join(base, reference), expected, "{reference}");
        }
        assert_eq!(
            join("file:///a/_build/html/index.html", "_static/x.css"),
            "file:///a/_build/html/_static/x.css"
        );
        assert_eq!(join("https://h", "x.css"), "https://h/x.css");
    }

    #[test]
    fn a_path_and_an_extension_leave_out_query_and_fragment() {
        assert_eq!(path_of("https://h/a/b.PNG?x=1#y"), "/a/b.PNG");
        assert_eq!(extension("https://h/a/b.PNG?x.y=1#z"), "png");
        assert_eq!(scheme_of("HTTP://h/").as_deref(), Some("http"));
        assert_eq!(
            scheme_of("data:image/png;base64,xx").as_deref(),
            Some("data")
        );
        assert_eq!(unquote("a%20b%zz%2"), "a b%zz%2");
    }
}
