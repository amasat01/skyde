//! The Dock icon while the app runs: the glyph in the chrome's accent, so the icon follows
//! the theme colour chosen in the app. The bundle's own icon (Resources/Assets.car) stays what
//! Finder, Launchpad and the Dock show when the app is not running.
//!
//! The page tells the accent in force through the guarded route `POST /api/app/icon {accent}`
//! (`frontend/appicon.js`). A Dock icon set at run time is a flat picture the system does not
//! restyle, so it is drawn only for the default icon look (a light or dark tile, as the system's
//! own setting says); under the tinted and clear looks the bundle's icon is put back, which the
//! system restyles itself. The look is read again every few seconds: it can change while the app
//! runs.

use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use objc2::{AllocAnyThread, MainThreadMarker};
use objc2_app_kit::{NSApplication, NSImage};
use objc2_foundation::{NSData, NSString, NSUserDefaults};
use serde_json::Value;
use tauri::AppHandle;

/// The glyph layer of the bundle's icon, in the icon's own accent.
const GLYPH: &str = include_str!("../icons/AppIcon.icon/Assets/glyph.svg");
/// The colour the glyph is drawn in in `GLYPH`: the chrome's default accent.
const GLYPH_ACCENT: &str = "#0066d6";
/// The tile of the macOS icon grid on a 1024 px canvas (as the system draws it from the bundle's
/// icon): an 824 px square with 185 px corners.
const TILE: &str = r#"<rect x="100" y="100" width="824" height="824" rx="185" fill="TILE"/>"#;
/// Tile colours of the default look: the light one is the bundle's icon fill.
const LIGHT_TILE: &str = "#ffffff";
const DARK_TILE: &str = "#1e1e1e";
/// Time between two reads of the icon look and the appearance.
const POLL: Duration = Duration::from_secs(3);

/// How the system draws app icons (System Settings > Appearance > Icon & widget style).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Look {
    /// The default look, on a light or dark tile.
    Default { dark: bool },
    /// Tinted, clear, or a look this does not know: the system restyles the bundle's icon.
    System,
}

impl Look {
    /// The look from `AppleIconAppearanceTheme` (macOS 26: `Regular`, `Tinted` or `Clear`, then
    /// `Light`, `Dark` or nothing for following the appearance) and whether the appearance is dark
    /// (`AppleInterfaceStyle`). Before macOS 26 the setting is absent: the default look.
    fn from_settings(theme: Option<&str>, appearance_dark: bool) -> Self {
        let Some(rest) = theme.map_or(Some(""), |theme| theme.strip_prefix("Regular")) else {
            return Self::System;
        };
        let dark = match rest {
            "Light" => false,
            "Dark" => true,
            _ => appearance_dark,
        };
        Self::Default { dark }
    }

    /// The look now, from the user's settings.
    fn current() -> Self {
        let defaults = NSUserDefaults::standardUserDefaults();
        let read = |key: &str| {
            defaults
                .stringForKey(&NSString::from_str(key))
                .map(|value| value.to_string())
        };
        let appearance_dark = read("AppleInterfaceStyle").as_deref() == Some("Dark");
        Self::from_settings(read("AppleIconAppearanceTheme").as_deref(), appearance_dark)
    }
}

/// The icon to show: `None` puts the bundle's icon back.
fn icon_svg(accent: &str, look: Look) -> Option<String> {
    let Look::Default { dark } = look else {
        return None;
    };
    let tile = TILE.replace("TILE", if dark { DARK_TILE } else { LIGHT_TILE });
    let glyph = GLYPH.replace(GLYPH_ACCENT, accent);
    Some(format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" viewBox="0 0 1024 1024">{tile}{glyph}</svg>"#
    ))
}

/// `accent` when it is a `#rrggbb` colour.
///
/// # Errors
/// The body has no such `accent`.
fn parse(body: &Value) -> Result<String, String> {
    match body.get("accent").and_then(Value::as_str) {
        Some(hex)
            if hex.len() == 7
                && hex.starts_with('#')
                && hex[1..].chars().all(|c| c.is_ascii_hexdigit()) =>
        {
            Ok(hex.to_ascii_lowercase())
        }
        _ => Err("the body needs {\"accent\": \"#rrggbb\"}".to_owned()),
    }
}

/// Show `svg` as the Dock icon, or the bundle's icon for `None`; on the main thread.
fn show(svg: Option<&str>, mtm: MainThreadMarker) {
    let app = NSApplication::sharedApplication(mtm);
    let image = svg.and_then(|svg| {
        let data = NSData::with_bytes(svg.as_bytes());
        NSImage::initWithData(NSImage::alloc(), &data)
    });
    // SAFETY: called on the main thread (the marker), with an image or nil, as AppKit takes it.
    unsafe { app.setApplicationIconImage(image.as_deref()) };
}

/// What the Dock shows: the accent the page last told, and the look it was drawn for.
#[derive(Default)]
pub(crate) struct Dock {
    shown: Mutex<Option<(String, Look)>>,
    accent: Mutex<Option<String>>,
    watching: OnceLock<()>,
}

impl Dock {
    /// Draw the icon again when the accent or the look changed since the last drawing.
    fn refresh(&self, app: &AppHandle) {
        let Some(accent) = self
            .accent
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
        else {
            return;
        };
        let wanted = (accent, Look::current());
        let mut shown = self.shown.lock().unwrap_or_else(PoisonError::into_inner);
        if shown.as_ref() == Some(&wanted) {
            return;
        }
        let svg = icon_svg(&wanted.0, wanted.1);
        *shown = Some(wanted);
        // a refused dispatch means the event loop has ended: there is no Dock icon to change
        let _ = app.run_on_main_thread(move || {
            if let Some(mtm) = MainThreadMarker::new() {
                show(svg.as_deref(), mtm);
            }
        });
    }

    /// Take `accent` from the page, draw, and from the first one on follow the look.
    fn take(self: &Arc<Self>, accent: String, app: &AppHandle) {
        *self.accent.lock().unwrap_or_else(PoisonError::into_inner) = Some(accent);
        self.refresh(app);
        if self.watching.set(()).is_ok() {
            let (dock, app) = (Arc::clone(self), app.clone());
            std::thread::spawn(move || {
                loop {
                    std::thread::sleep(POLL);
                    dock.refresh(&app);
                }
            });
        }
    }
}

/// `POST /api/app/icon {accent}`: show the Dock icon in `accent` (`#rrggbb`); answers 204.
pub(crate) async fn set_accent(
    axum::Extension(handle): axum::Extension<Arc<OnceLock<AppHandle>>>,
    axum::Extension(dock): axum::Extension<Arc<Dock>>,
    body: axum::body::Bytes,
) -> Response {
    let accent = match serde_json::from_slice::<Value>(&body)
        .map_err(|error| error.to_string())
        .and_then(|body| parse(&body))
    {
        Ok(accent) => accent,
        Err(problem) => return (StatusCode::BAD_REQUEST, problem).into_response(),
    };
    let Some(app) = handle.get() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            "the app is not running yet",
        )
            .into_response();
    };
    dock.take(accent, app);
    StatusCode::NO_CONTENT.into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_default_look_follows_its_own_setting_or_the_appearance() {
        let look = Look::from_settings;
        assert_eq!(
            look(Some("RegularDark"), false),
            Look::Default { dark: true }
        );
        assert_eq!(
            look(Some("RegularLight"), true),
            Look::Default { dark: false }
        );
        assert_eq!(look(Some("Regular"), true), Look::Default { dark: true });
        assert_eq!(look(None, false), Look::Default { dark: false });
    }

    #[test]
    fn the_tinted_clear_and_unknown_looks_are_left_to_the_system() {
        for theme in ["TintedDark", "ClearLight", "Clear", "Something"] {
            assert_eq!(
                Look::from_settings(Some(theme), false),
                Look::System,
                "{theme}"
            );
        }
    }

    #[test]
    fn the_icon_is_the_glyph_in_the_accent_on_the_looks_tile() {
        assert_eq!(
            GLYPH.matches(GLYPH_ACCENT).count(),
            2,
            "the glyph's fill and stroke"
        );
        let svg = icon_svg("#ff5257", Look::Default { dark: true }).unwrap_or_default();
        assert!(svg.contains(r##"fill="#1e1e1e""##) && svg.matches("#ff5257").count() == 2);
        assert!(!svg.contains(GLYPH_ACCENT));
        assert!(
            icon_svg("#ff5257", Look::Default { dark: false })
                .is_some_and(|svg| svg.contains(r##"fill="#ffffff""##))
        );
        assert_eq!(icon_svg("#ff5257", Look::System), None);
    }

    #[test]
    #[expect(
        clippy::float_cmp,
        reason = "the size is the SVG's whole-pixel width and height, exact in f64"
    )]
    fn appkit_reads_the_icon_as_a_full_size_image() {
        let svg = icon_svg("#62ba46", Look::Default { dark: false }).unwrap_or_default();
        let data = NSData::with_bytes(svg.as_bytes());
        let image = NSImage::initWithData(NSImage::alloc(), &data);
        let size = image.map(|image| image.size());
        assert!(size.is_some_and(|size| size.width == 1024.0 && size.height == 1024.0));
    }

    #[test]
    fn the_accent_is_a_six_digit_hex_colour() {
        assert_eq!(
            parse(&json!({"accent": "#FF5257"})),
            Ok("#ff5257".to_owned())
        );
        for bad in [
            json!({}),
            json!({"accent": "red"}),
            json!({"accent": "#ff525"}),
        ] {
            assert!(parse(&bad).is_err(), "{bad}");
        }
    }
}
