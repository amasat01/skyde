//! Template importers: every kind produces the same theme JSON (`docs/FORMATS.md` "Theme JSON").
//! Kinds: a `PowerPoint` file (`pptx`, stream B), a Sphinx folder (a directory holding `conf.py`)
//! or an http(s) URL (`web`, stream C).

pub mod pptx;
pub mod web;

use std::path::{Path, PathBuf};

use serde_json::Value;
use skyde_service::Error;

use crate::Ctx;

/// Where a built theme's files are served: + `<hash>/`.
pub const ASSET_URL: &str = "/plugins/slides/api/theme_asset/";
/// The logical width of a slide in every theme's SVG backgrounds and boxes.
pub const STAGE_W: u32 = 1920;
/// The logical height of a slide, as `STAGE_W`.
pub const STAGE_H: u32 = 1080;

/// What a theme build is given besides its spec.
#[derive(Clone, Debug, Default)]
pub struct ThemeOpts {
    /// `light` or `dark`.
    pub mode: String,
    /// The interpreter that builds a Sphinx folder (the user's own; "" for none).
    pub python: String,
    /// The folder built themes are cached in (needed for a Sphinx folder or a URL).
    pub cache: PathBuf,
    /// Build afresh even when the theme is cached (the cache then changes only on success).
    pub rebuild: bool,
}

/// Whether the cached theme of the URL `spec` is out of date with its site, rebuilding it when it
/// is; see `web::check`.
///
/// # Errors
/// As `web::check`.
pub async fn check_theme(spec: &str, opts: &ThemeOpts, ctx: &Ctx) -> Result<Value, Error> {
    web::check_site(spec, opts, ctx).await
}

/// `#RRGGBB` of three float channels, each rounded (half to even, as the theme files were made)
/// and clamped to 0..255.
#[must_use]
pub fn hex_color(channels: [f64; 3]) -> String {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the value is rounded and clamped to 0..255 first"
    )]
    let byte = |v: f64| v.round_ties_even().clamp(0.0, 255.0) as u8;
    format!(
        "#{:02X}{:02X}{:02X}",
        byte(channels[0]),
        byte(channels[1]),
        byte(channels[2])
    )
}

/// True when `path` names a `PowerPoint` presentation or template (`.pptx`, `.potx`): the two are
/// the same package, so a template reads, themes and exports as a presentation does.
#[must_use]
pub fn is_powerpoint_file(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("pptx") || ext.eq_ignore_ascii_case("potx"))
}

/// True when `spec` is an http(s) URL with a host (decided by its scheme, not by a name prefix).
#[must_use]
pub fn is_url(spec: &str) -> bool {
    let Some((scheme, rest)) = spec.split_once("://") else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https") && !host.is_empty()
}

/// Theme JSON for `spec`: a path relative to `base_dir` (a `PowerPoint` file or a Sphinx folder),
/// or a URL, and whether it came from the cache of built web themes.
///
/// # Errors
/// The spec is none of the three kinds, or its builder refused; the message names it.
pub async fn load_theme(
    spec: &str,
    base_dir: &Path,
    opts: &ThemeOpts,
    ctx: &Ctx,
) -> Result<(Value, bool), Error> {
    if is_url(spec) {
        return web::load(spec, opts, ctx).await;
    }
    let path = std::path::absolute(base_dir.join(spec)).unwrap_or_else(|_| base_dir.join(spec));
    if path.is_dir() {
        if !path.join("conf.py").is_file() {
            return Err(Error::refused(
                format!("{spec} is a folder without conf.py: not a Sphinx project"),
                400,
            ));
        }
        return web::load(&path.to_string_lossy(), opts, ctx).await;
    }
    if !is_powerpoint_file(&path) {
        return Err(Error::refused(
            format!(
                "unsupported template {spec:?}: expected a .pptx or .potx file, a Sphinx folder \
                 or a URL"
            ),
            400,
        ));
    }
    let built = tokio::task::spawn_blocking(move || pptx::load_theme(&path)).await;
    built
        .map_err(|defect| Error::Internal(format!("the pptx theme import failed: {defect}")))?
        .map(|theme| (theme, false))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colour_rounds_half_to_even_and_clamps() {
        assert_eq!(hex_color([2.5, 3.5, 300.0]), "#0204FF");
        assert_eq!(hex_color([-4.0, 127.49, 127.5]), "#007F80");
    }

    #[test]
    fn a_powerpoint_file_is_a_presentation_or_a_template_in_any_case() {
        for name in ["deck.pptx", "house.potx", "HOUSE.POTX", "a.b.PpTx"] {
            assert!(is_powerpoint_file(Path::new(name)), "{name}");
        }
        for name in [
            "deck.ppt",
            "notes.txt",
            "pptx",
            "folder/potx",
            "deck.pptx.md",
        ] {
            assert!(!is_powerpoint_file(Path::new(name)), "{name}");
        }
    }

    #[test]
    fn a_url_is_told_by_its_scheme_and_host() {
        assert!(is_url("https://example.org/docs/"));
        assert!(is_url("HTTP://example.org"));
        assert!(!is_url("https:///nohost"));
        assert!(!is_url("theme/https.pptx"));
        assert!(!is_url("ftp://example.org"));
    }
}
