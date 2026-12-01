//! The font families the page's Code font setting offers: every family installed on this Mac, and
//! the families `PowerPoint` brings for its own use.
//!
//! The page asks with `GET /api/app/fonts` and gets `{mac: [...], powerpoint: [...]}`, each sorted.
//! The Mac's come from `NSFontManager`. `PowerPoint` keeps its own fonts inside its bundle, where only
//! Office sees them, so their families are read from the files' `name` tables; `powerpoint` lists
//! only the ones the Mac does not have (the page shows a fallback for them, a .pptx names them).

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::{Arc, OnceLock};

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use objc2::MainThreadMarker;
use objc2_app_kit::NSFontManager;
use serde_json::json;
use tauri::AppHandle;

/// Where `PowerPoint` for Mac keeps the fonts it brings.
const POWERPOINT_FONTS: &str = "/Applications/Microsoft PowerPoint.app/Contents/Resources/DFonts";

/// Read the big-endian `u16` at `at`.
fn be16(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

/// Read the big-endian `u32` at `at`, as an offset.
fn be32(bytes: &[u8], at: usize) -> Option<usize> {
    usize::try_from(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?)).ok()
}

/// The text of one `name` record: UTF-16BE for Unicode and Windows records, one byte per character
/// for Macintosh Roman ones (family names are ASCII in practice); other encodings are skipped.
fn record_text(platform: u16, encoding: u16, raw: &[u8]) -> Option<String> {
    match (platform, encoding) {
        (0, _) | (3, 1) => {
            let units: Vec<u16> = raw
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| u16::from_be_bytes(*pair))
                .collect();
            String::from_utf16(&units).ok()
        }
        (1, 0) => Some(raw.iter().map(|&byte| char::from(byte)).collect()),
        _ => None,
    }
}

/// The family name in the `name` table of the font file `bytes` (the first font of a collection):
/// the typographic family (name 16) over the plain one (name 1), English over other languages.
fn family_name(bytes: &[u8]) -> Option<String> {
    let font = if bytes.get(0..4)? == b"ttcf" {
        be32(bytes, 12)?
    } else {
        0
    };
    let tables = usize::from(be16(bytes, font + 4)?);
    let name = (0..tables).find_map(|i| {
        let record = font + 12 + 16 * i;
        (bytes.get(record..record + 4)? == b"name").then(|| be32(bytes, record + 8))?
    })?;
    let strings = name + usize::from(be16(bytes, name + 4)?);
    let mut best: Option<(u8, String)> = None;
    for i in 0..usize::from(be16(bytes, name + 2)?) {
        let record = name + 6 + 12 * i;
        let [platform, encoding, language, id, length, offset] =
            [0, 2, 4, 6, 8, 10].map(|field| be16(bytes, record + field).unwrap_or(u16::MAX));
        if id != 1 && id != 16 {
            continue;
        }
        let start = strings + usize::from(offset);
        let Some(text) = bytes
            .get(start..start + usize::from(length))
            .and_then(|raw| record_text(platform, encoding, raw))
        else {
            continue;
        };
        let english = (platform == 3 && language == 0x0409) || (platform == 1 && language == 0);
        let rank = u8::from(id == 16) * 4 + u8::from(english) * 2 + u8::from(platform == 3);
        if best.as_ref().is_none_or(|(kept, _)| rank > *kept) {
            best = Some((rank, text));
        }
    }
    best.map(|(_, text)| text)
}

/// The families of the font files in `folder` (`.ttf`, `.otf`, `.ttc`); unreadable files are left
/// out. A missing folder (`PowerPoint` not installed) gives none.
fn families_in(folder: &Path) -> BTreeSet<String> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return BTreeSet::new();
    };
    entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| ["ttf", "otf", "ttc"].contains(&e.to_ascii_lowercase().as_str()))
        })
        .filter_map(|path| std::fs::read(path).ok())
        .filter_map(|bytes| family_name(&bytes))
        .collect()
}

/// The families installed on this Mac, as `NSFontManager` lists them.
fn mac_families(mtm: MainThreadMarker) -> BTreeSet<String> {
    let manager = NSFontManager::sharedFontManager(mtm);
    manager
        .availableFontFamilies()
        .iter()
        .map(|family| family.to_string())
        .collect()
}

/// `GET /api/app/fonts`: `{mac, powerpoint}`, the families the Code font setting offers.
pub(crate) async fn list(
    axum::Extension(handle): axum::Extension<Arc<OnceLock<AppHandle>>>,
) -> Response {
    let Some(app) = handle.get() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            "the window is not open yet",
        )
            .into_response();
    };
    // AppKit's font manager answers on the main thread only
    let (done, listed) = tokio::sync::oneshot::channel();
    let sent = app.run_on_main_thread(move || {
        let _ = done.send(MainThreadMarker::new().map(mac_families));
    });
    if let Err(error) = sent {
        return (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()).into_response();
    }
    let Ok(Some(mac)) = listed.await else {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            "the font list ended without an answer",
        )
            .into_response();
    };
    let powerpoint = tokio::task::spawn_blocking(|| families_in(Path::new(POWERPOINT_FONTS)))
        .await
        .unwrap_or_default();
    let own: Vec<&String> = powerpoint.difference(&mac).collect();
    axum::Json(json!({ "mac": mac, "powerpoint": own })).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_family_of_a_font_file_and_of_a_collection_is_read_from_its_name_table() {
        // the oracle: fonts every macOS has, whose family names are fixed
        for (file, family) in [
            ("/System/Library/Fonts/Menlo.ttc", "Menlo"),
            (
                "/System/Library/Fonts/Supplemental/Courier New.ttf",
                "Courier New",
            ),
        ] {
            let bytes = std::fs::read(file).unwrap_or_default();
            assert_eq!(family_name(&bytes).as_deref(), Some(family), "{file}");
        }
    }

    #[test]
    fn bytes_that_are_no_font_have_no_family() {
        assert_eq!(family_name(b"not a font at all"), None);
        assert_eq!(family_name(&[]), None);
    }

    #[test]
    fn a_folder_that_does_not_exist_has_no_families() {
        assert!(families_in(Path::new("/no/such/folder")).is_empty());
    }
}
