//! The paper of an exported PDF: the page size the document's print style states, in points.

use serde_json::Value;

/// Points per CSS pixel: a CSS pixel is 1/96 inch and a point 1/72 inch.
const POINTS_PER_PIXEL: f64 = 0.75;
/// The largest side accepted, in CSS pixels: a printed page is never a poster.
const MAX_PIXELS: f64 = 20_000.0;

/// A page size in points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Paper {
    pub(crate) width: f64,
    pub(crate) height: f64,
}

impl Paper {
    /// The paper of a page `width` x `height` CSS pixels.
    ///
    /// # Errors
    /// A side is not a number above zero and at most 20000.
    pub(crate) fn from_pixels(width: f64, height: f64) -> Result<Self, String> {
        let fits = |side: f64| side > 0.0 && side <= MAX_PIXELS;
        if !fits(width) || !fits(height) {
            return Err(format!(
                "page size {width} x {height} px is not a printable page"
            ));
        }
        Ok(Self {
            width: width * POINTS_PER_PIXEL,
            height: height * POINTS_PER_PIXEL,
        })
    }
}

/// What the page asks to print: its page size when its print style states one, and the file name
/// to suggest.
#[derive(Debug, PartialEq)]
pub(crate) struct PrintRequest {
    pub(crate) paper: Option<Paper>,
    pub(crate) file_name: String,
}

impl PrintRequest {
    /// Read the page's `{width?, height?, name?}` (page size in CSS pixels, the document title).
    ///
    /// # Errors
    /// Only one of `width` and `height` is given, or the size is not a printable page.
    pub(crate) fn parse(body: &Value) -> Result<Self, String> {
        let paper = match (body["width"].as_f64(), body["height"].as_f64()) {
            (Some(width), Some(height)) => Some(Paper::from_pixels(width, height)?),
            (None, None) => None,
            _ => return Err("a page size needs both width and height".to_owned()),
        };
        Ok(Self {
            paper,
            file_name: file_name(body["name"].as_str().unwrap_or_default()),
        })
    }
}

/// `title` as the PDF's suggested file name: no path separators, ending in `.pdf`.
fn file_name(title: &str) -> String {
    let clean: String = title
        .chars()
        .map(|c| {
            if matches!(c, '/' | ':' | '\\') {
                '-'
            } else {
                c
            }
        })
        .collect();
    let stem = clean.trim().trim_end_matches(".pdf").trim();
    format!("{}.pdf", if stem.is_empty() { "document" } else { stem })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap is the test's failure")]

    use serde_json::json;

    use super::*;

    #[test]
    fn a_1920_by_1080_pixel_slide_is_1440_by_810_points() {
        // the oracle: 96 pixels and 72 points are both one inch
        let paper = Paper::from_pixels(1920.0, 1080.0).unwrap();
        assert_eq!((paper.width, paper.height), (1440.0, 810.0));
    }

    #[test]
    fn a_side_that_is_not_a_printable_page_is_refused() {
        for (width, height) in [
            (0.0, 10.0),
            (-1.0, 10.0),
            (10.0, f64::NAN),
            (30_000.0, 10.0),
        ] {
            assert!(
                Paper::from_pixels(width, height).is_err(),
                "{width} x {height}"
            );
        }
    }

    #[test]
    fn a_request_without_a_page_size_leaves_the_paper_to_the_system() {
        let request = PrintRequest::parse(&json!({"name": "Talk: A/B.pdf"})).unwrap();
        assert_eq!(
            request,
            PrintRequest {
                paper: None,
                file_name: "Talk- A-B.pdf".into()
            }
        );
        assert_eq!(
            PrintRequest::parse(&json!({})).unwrap().file_name,
            "document.pdf"
        );
        assert!(PrintRequest::parse(&json!({"width": 10})).is_err());
    }
}
