//! The theme's own assets: the site's logo and the font files its sampled families really use,
//! downloaded into the theme's cache folder.

use std::path::Path;

use serde_json::{Value, json};

use super::fetch::{Fetcher, MAX_ASSET};
use super::tokens::{family, is_font};
use super::url;

/// The most font files a theme takes.
const MAX_FONTS: usize = 12;
/// Font formats taken, in order of preference.
const FONT_FORMATS: [&str; 2] = ["woff2", "woff"];
/// Image types taken as the logo.
const LOGO_TYPES: [&str; 6] = ["svg", "png", "jpg", "jpeg", "gif", "webp"];

/// True for a weight CSS can state: `400`, `100 900`, `normal` or `bold`.
fn is_weight(weight: &str) -> bool {
    let digits = |part: &str| part.len() == 3 && part.bytes().all(|b| b.is_ascii_digit());
    match weight.split_once(' ') {
        Some((low, high)) => digits(low) && digits(high),
        None => digits(weight) || weight == "normal" || weight == "bold",
    }
}

/// Download the logo and the `woff2`/`woff` faces actually used by the sampled font families into
/// `dir`; the answer lists `fonts` and, when there is one, `logo` and `logo_ratio`.
pub(super) async fn save_assets(sample: &Value, dir: &Path, fetcher: &Fetcher<'_>) -> Value {
    let used: Vec<String> = ["body", "h1", "code", "pre"]
        .iter()
        .filter_map(|role| sample[role]["family"].as_str())
        .filter_map(family)
        .map(|f| f.to_lowercase())
        .collect();
    let mut fonts: Vec<Value> = Vec::new();
    let text = |value: &Value, key: &str| value[key].as_str().unwrap_or_default().to_owned();
    for face in sample["loaded"].as_array().into_iter().flatten() {
        let name = text(face, "family");
        if fonts.len() >= MAX_FONTS || !used.contains(&name.to_lowercase()) || !is_font(&name) {
            continue;
        }
        let same = |rule: &&Value| {
            ["family", "weight", "style"]
                .iter()
                .all(|key| rule[key] == face[key])
        };
        let Some(rule) = sample["rules"].as_array().into_iter().flatten().find(same) else {
            continue;
        };
        for format in FONT_FORMATS {
            let wanted = |address: &&str| {
                url::path_of(address)
                    .to_lowercase()
                    .ends_with(&format!(".{format}"))
            };
            let address = rule["urls"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .find(wanted);
            let data = match address {
                Some(address) => fetcher.fetch(address, MAX_ASSET).await,
                None => None,
            };
            let Some(data) = data.filter(|d| !d.is_empty()) else {
                continue;
            };
            let file = format!("font{}.{format}", fonts.len());
            if std::fs::write(dir.join(&file), data).is_err() {
                continue;
            }
            let (weight, style) = (text(face, "weight"), text(face, "style"));
            fonts.push(json!({
                "family": name,
                "weight": if is_weight(&weight) { weight } else { "400".to_owned() },
                "style": if ["normal", "italic", "oblique"].contains(&style.as_str()) { style } else { "normal".to_owned() },
                "file": file,
            }));
            break;
        }
    }
    let mut assets = json!({"fonts": fonts});
    let source = sample["logo"]["src"].as_str().filter(|s| !s.is_empty());
    if let Some(source) = source {
        let extension = url::path_of(source)
            .rsplit_once('.')
            .map_or(url::path_of(source), |(_, e)| e)
            .to_lowercase();
        let data = if LOGO_TYPES.contains(&extension.as_str()) {
            fetcher
                .fetch(source, MAX_ASSET)
                .await
                .filter(|d| !d.is_empty())
        } else {
            None
        };
        if let Some(data) = data {
            let file = format!("logo.{extension}");
            if std::fs::write(dir.join(&file), data).is_ok() {
                let (width, height) = (
                    sample["logo"]["w"].as_f64().unwrap_or(0.0),
                    sample["logo"]["h"].as_f64().unwrap_or(0.0),
                );
                let ratio = if width > 0.0 && height > 0.0 {
                    (width / height * 1e4).round() / 1e4
                } else {
                    3.0
                };
                assets["logo"] = json!(file);
                assets["logo_ratio"] = json!(ratio);
            }
        }
    }
    assets
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap is the test's failure")]

    use super::super::fetch::{Got, tests::Canned};
    use super::*;

    #[tokio::test]
    async fn font_assets_only_for_used_families_and_formats() {
        let dir = std::env::temp_dir().join(format!("skyde-assets-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let body = |text: &str| Got {
            status: 200,
            location: None,
            body: text.as_bytes().to_vec(),
        };
        let canned = Canned(vec![
            ("h/a.woff2", body("FONThttp://h/a.woff2")),
            ("h/a.woff", body("woff")),
        ]);
        let fetcher = Fetcher::new(&canned, true);
        let sample = json!({
            "body": {"family": "Lato, sans-serif"}, "h1": null, "code": null, "pre": null, "logo": null,
            "loaded": [
                {"family": "Lato", "weight": "400", "style": "normal"},
                {"family": "Lato", "weight": "700", "style": "italic"},
                {"family": "Icons", "weight": "400", "style": "normal"},
            ],
            "rules": [
                {"family": "Lato", "weight": "400", "style": "normal",
                 "urls": ["http://h/a.ttf", "http://h/a.woff", "http://h/a.woff2"]},
                {"family": "Lato", "weight": "700", "style": "italic", "urls": ["http://h/b.ttf"]},
                {"family": "Icons", "weight": "400", "style": "normal", "urls": ["http://h/i.woff2"]},
            ],
        });
        let assets = save_assets(&sample, &dir, &fetcher).await;
        let written = std::fs::read(dir.join("font0.woff2")).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            assets["fonts"],
            json!([{"family": "Lato", "weight": "400", "style": "normal", "file": "font0.woff2"}])
        );
        // woff2 preferred; no ttf, no icon font
        assert_eq!(written, b"FONThttp://h/a.woff2");
        assert!(assets.get("logo").is_none());
    }

    #[test]
    fn a_weight_is_a_css_weight() {
        assert!(is_weight("400") && is_weight("100 900") && is_weight("bold"));
        assert!(!is_weight("4000") && !is_weight("x") && !is_weight("100  900"));
    }
}
