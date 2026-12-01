//! The fixed pages of the share listener, and the one stylesheet they wear.
//!
//! Only these paths are served, nothing from disk by request path. The stylesheet starts with the
//! app's own look (the tokens at the top of `chrome.css` and `renderers.css`), then the feeding
//! plugin's styles without their font faces (the pages load no font), then the share's own rules,
//! so shared slides look like the presenter's.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use skyde_core::error::Result;

/// A page: its bytes and content type.
pub struct Page {
    /// The bytes sent.
    pub body: Vec<u8>,
    /// The `Content-Type` sent.
    pub content_type: &'static str,
}

/// Remove every `@font-face { ... }` block from a stylesheet.
fn without_font_faces(css: &[u8]) -> Vec<u8> {
    let text = String::from_utf8_lossy(css);
    let mut kept = String::new();
    let mut rest = text.as_ref();
    while let Some(start) = rest.find("@font-face") {
        kept.push_str(&rest[..start]);
        let block = &rest[start..];
        let end = block.find('}').map_or(block.len(), |close| close + 1);
        rest = &block[end..];
    }
    kept.push_str(rest);
    kept.into_bytes()
}

/// Every page by request path; `frontend` is the editor's page folder (its colour code and
/// stylesheets are shared), `styles` the feeding plugin's stylesheets, in order.
///
/// # Errors
/// A file cannot be read.
pub fn load(frontend: &Path, styles: &[PathBuf]) -> Result<HashMap<&'static str, Page>> {
    let script = "text/javascript";
    let mut pages = HashMap::new();
    let fixed: [(&'static str, &'static [u8], &'static str); 3] = [
        ("/r", include_bytes!("../assets/remote.html"), "text/html"),
        ("/v", include_bytes!("../assets/viewer.html"), "text/html"),
        ("/share.js", include_bytes!("../assets/share.js"), script),
    ];
    for (path, body, content_type) in fixed {
        pages.insert(
            path,
            Page {
                body: body.to_vec(),
                content_type,
            },
        );
    }
    // the editor's own colour code, so the pages wear the same themes (look.js imports the others)
    for (path, file) in [
        ("/look.js", "look.js"),
        ("/colour.js", "colour.js"),
        ("/vendor/material-colors.js", "vendor/material-colors.js"),
    ] {
        pages.insert(
            path,
            Page {
                body: std::fs::read(frontend.join(file))?,
                content_type: script,
            },
        );
    }
    let chrome = std::fs::read(frontend.join("chrome.css"))?;
    let tokens_end = chrome
        .windows(8)
        .position(|w| w == b"[hidden]")
        .unwrap_or(chrome.len());
    let mut css = chrome[..tokens_end].to_vec();
    css.extend(std::fs::read(frontend.join("renderers.css"))?);
    for style in styles {
        css.extend(without_font_faces(&std::fs::read(style)?));
    }
    css.extend_from_slice(include_bytes!("../assets/share.css"));
    pages.insert(
        "/share.css",
        Page {
            body: css,
            content_type: "text/css",
        },
    );
    Ok(pages)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap is the test's failure")]

    use super::*;

    #[test]
    fn font_faces_are_removed_and_the_rest_of_a_stylesheet_stays() {
        let css = b"a{b:c}@font-face { font-family: x; src: url(y) }.t{u:v}@font-face{z:1}";
        assert_eq!(without_font_faces(css), b"a{b:c}.t{u:v}");
    }

    /// The stylesheet's text after loading `styles` from `folder` in the order given.
    fn stylesheet(frontend: &Path, styles: &[PathBuf]) -> String {
        let mut pages = load(frontend, styles).unwrap();
        String::from_utf8(pages.remove("/share.css").unwrap().body).unwrap()
    }

    #[test]
    fn the_stylesheet_carries_the_feeding_plugins_styles_in_the_order_given() {
        let folder = tempfile::tempdir().unwrap();
        let frontend = folder.path().join("frontend");
        crate::probe::write_frontend(&frontend);
        let (first, second) = (
            folder.path().join("first.css"),
            folder.path().join("second.css"),
        );
        std::fs::write(
            &first,
            "@font-face { font-family: F; src: url(f.woff2); }\n.first-look { color: red; }\n",
        )
        .unwrap();
        std::fs::write(&second, ".second-look { color: blue; }\n").unwrap();

        let css = stylesheet(&frontend, &[first.clone(), second.clone()]);
        let at = |needle: &str| css.find(needle).unwrap();
        // the app's own look, then the plugin's styles, then the share's own rules
        assert!(at("--chrome") < at(".renderers") && at(".renderers") < at(".first-look"));
        assert!(at(".first-look") < at(".second-look"));
        assert!(css.ends_with(include_str!("../assets/share.css")));
        assert!(!css.contains("@font-face"), "the pages load no font");

        // the order is the caller's (a manifest's), not the files' names
        let css = stylesheet(&frontend, &[second, first]);
        assert!(css.find(".second-look").unwrap() < css.find(".first-look").unwrap());
    }
}
