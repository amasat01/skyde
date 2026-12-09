//! The theme of a web page or a Sphinx folder: the page's computed styles, sampled by the open
//! page in a hidden frame on the web proxy's origin (`host/page_request` `sample`), turned into
//! the shared theme JSON (`docs/FORMATS.md` "Theme JSON"). Assets are cached under the theme's
//! folder in `opts.cache` and served by the half's `theme_asset`.

mod assets;
mod fetch;
mod native;
mod sphinx;
mod stamp;
mod tokens;
mod url;

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::Path;

use futures::future::BoxFuture;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use skyde_fetch::Refused;
use skyde_service::{Error, HostLink};

pub use fetch::{Got, Http, Public};

use self::fetch::{Allowed, Fetcher, MAX_CSS};
use super::{ASSET_URL, STAGE_H, STAGE_W, ThemeOpts, is_url};
use crate::Ctx;

/// Part of every cache key: change it when the theme JSON gains or changes members, so older
/// cached themes are rebuilt.
const CACHE_FORMAT: &str = "native4";

/// The page-side scripts: the sampled styles, the stylesheets' rules and the markup snapshot,
/// each a function expression the open page runs in the sampled document.
const SAMPLE_JS: &str = include_str!("web/sample.js");
const DUMP_JS: &str = include_str!("web/dump.js");
const SNAPSHOT_JS: &str = include_str!("web/snapshot.js");
const COLLECT_JS: &str = include_str!("web/collect.js");
const TEXT_DUMP_JS: &str = include_str!("web/text_dump.js");

/// The host as a theme build asks it: `host/page_request` (the page that samples),
/// `host/tree_files` (the folder's files) and `host/run_local` (a Sphinx build).
pub trait Asker: Send + Sync {
    /// The result of the host request `method`.
    fn ask<'a>(&'a self, method: &'a str, params: Value) -> BoxFuture<'a, Result<Value, Error>>;
}

impl Asker for HostLink {
    fn ask<'a>(&'a self, method: &'a str, params: Value) -> BoxFuture<'a, Result<Value, Error>> {
        Box::pin(self.request(method, params))
    }
}

/// What a theme build talks to: the host, and the network for assets.
pub struct Env<'a> {
    /// The host's requests.
    pub ask: &'a dyn Asker,
    /// The GET of assets.
    pub http: &'a dyn Http,
}

/// The CSS selectors the sampler looks the page's roles up by, in order of preference.
fn role_selectors() -> Value {
    json!({
        "body": ["body"],
        "article": ["article.bd-article", "main", "[role=main]", "div.document", "article", ".body"],
        "h1": ["article h1", "main h1", "[role=main] h1", "h1"],
        "h2": ["article h2", "main h2", "[role=main] h2", "h2"],
        "link": ["article a.reference", "main a", "article a", "[role=main] a", "a"],
        "header": [".bd-header", "header.header", ".wy-nav-top", "header", "nav.navbar", ".navbar",
                   ".related", "nav"],
        "code": ["article p code", "main p code", "code.literal", "p code", "code"],
        "pre": [".highlight pre", "div.highlight", "pre"],
        "admonition": [".admonition", ".alert", "div.note"],
    })
}

/// The selectors of the site's logo image.
fn logo_selectors() -> Value {
    json!([
        ".navbar-brand img",
        ".bd-header img",
        "header img",
        ".logo img",
        "img.logo",
        ".wy-side-nav-search img",
        "img"
    ])
}

/// The Pygments token classes each highlight token is read from.
fn highlight_classes() -> Value {
    json!({"--hl-keyword": ["k", "kn", "kd"], "--hl-string": ["s", "s2", "s1"],
           "--hl-number": ["mi", "m", "mf"], "--hl-comment": ["c", "c1", "cm"],
           "--hl-func": ["nf"], "--hl-type": ["nc"]})
}

/// The selectors of the site's footer.
fn footer_selectors() -> Value {
    json!([
        "footer.bd-footer",
        "footer",
        ".footer",
        "div[role=contentinfo]"
    ])
}

/// The one script the page runs in the sampled document: the sampled styles and, so that the
/// token theme still works without it, the native part (the stylesheets' rules, the markup
/// snapshot, the document's base URL).
fn collector() -> String {
    format!("({COLLECT_JS})([{SAMPLE_JS}, {DUMP_JS}, {SNAPSHOT_JS}])")
}

/// The script that dumps the rules of stylesheets given as text (the ones the sampled page could
/// not read itself), as the sampled page's own dump does.
fn text_dump() -> String {
    format!("({TEXT_DUMP_JS})({DUMP_JS})")
}

/// Run `script(args)` in `url` loaded by the open page and return its answer.
///
/// # Errors
/// No page is open, the page could not load `url`, or the script failed.
async fn sample_in_page(
    ask: &dyn Asker,
    url: &str,
    mode: &str,
    script: &str,
    args: Value,
) -> Result<Value, Error> {
    let params = json!({"kind": "sample", "params": {"url": url, "mode": mode, "script": script, "args": args}});
    ask.ask("host/page_request", params)
        .await
        .map_err(|error| Error::refused(error.to_string(), 409))
}

/// A file URL for `path`, its bytes percent-encoded as a browser would.
pub(super) fn file_url(path: &Path) -> String {
    let mut out = String::from("file://");
    for byte in path.to_string_lossy().bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

fn array(value: &Value) -> &[Value] {
    value.as_array().map_or(&[][..], Vec::as_slice)
}

/// The `native` block of the theme JSON: the scoped CSS file, header/footer snapshots, the
/// article chain and the sidebar classes.
async fn native_block(
    page: &Value,
    mode: &str,
    (dir, base): (&Path, &str),
    env: &Env<'_>,
    fetcher: &Fetcher<'_>,
) -> Result<Value, Error> {
    let document = page["base"].as_str().unwrap_or_default();
    let mut sheets: Vec<Value> = array(&page["sheets"]).to_vec();
    // a sheet the page could not read (another origin) is fetched here and its rules dumped by
    // the page from the text
    let mut texts: Vec<Option<Vec<u8>>> = Vec::new();
    for sheet in &sheets {
        let href = sheet["href"]
            .as_str()
            .filter(|h| !h.is_empty())
            .unwrap_or(document);
        let opaque =
            sheet["rules"].is_null() && (href.starts_with("http") || href.starts_with("file:"));
        texts.push(if opaque {
            fetcher.fetch(href, MAX_CSS).await
        } else {
            None
        });
    }
    let wanted: Vec<String> = texts
        .iter()
        .flatten()
        .map(|d| String::from_utf8_lossy(d).into_owned())
        .collect();
    let mut dumped = if wanted.is_empty() {
        Vec::new()
    } else {
        let answer =
            sample_in_page(env.ask, "about:blank", mode, &text_dump(), json!(wanted)).await?;
        array(&answer).to_vec()
    }
    .into_iter();
    let mut native = native::Native::new(dir, base, fetcher);
    let mut css = Vec::new();
    for (sheet, data) in sheets.iter_mut().zip(&texts) {
        let href = sheet["href"]
            .as_str()
            .filter(|h| !h.is_empty())
            .unwrap_or(document)
            .to_owned();
        if data.is_some() {
            sheet["rules"] = dumped.next().unwrap_or(Value::Null);
        }
        let mut rules = array(&sheet["rules"]).to_vec();
        if native::has_lost(&rules) {
            // the CSSOM dropped a shorthand: recover it from the stylesheet's source text
            let inline = sheet["text"].as_str().map(str::to_owned);
            let source = match (inline, data) {
                (Some(text), _) => Some(text),
                (None, Some(bytes)) => Some(String::from_utf8_lossy(bytes).into_owned()),
                (None, None) if sheet["href"].as_str().is_some_and(|h| !h.is_empty()) => fetcher
                    .fetch(&href, MAX_CSS)
                    .await
                    .map(|bytes| String::from_utf8_lossy(&bytes).into_owned()),
                (None, None) => None,
            };
            if let Some(source) = source.filter(|s| !s.is_empty()) {
                native::restore_shorthands(&mut rules, &native::source_shorthands(&source));
            }
        }
        let media = sheet["media"].as_str().unwrap_or_default();
        if native::print_only(media) {
            continue; // a print stylesheet: slides are drawn in the screen look
        }
        let text = native.emit(&rules, &href).await;
        if !text.is_empty() {
            css.push(if media.is_empty() {
                text
            } else {
                format!("@media {media}{{{text}}}")
            });
        }
    }
    let css_text = css.join("\n");
    std::fs::write(dir.join("native.css"), &css_text)
        .map_err(|error| Error::Internal(format!("native.css could not be written: {error}")))?;
    let snapshot = &page["snap"];
    let mut markup = Vec::new();
    for key in ["header", "footer"] {
        markup.push(match snapshot[key].as_str() {
            Some(html) => Value::String(native.html(html).await),
            None => Value::Null,
        });
    }
    let (footer, header) = (
        markup.pop().unwrap_or_default(),
        markup.pop().unwrap_or_default(),
    );
    Ok(json!({
        "css": "native.css",
        "header": header,
        "footer": footer,
        "article": snapshot["article"],
        "html_attrs": snapshot["html_attrs"],
        "body_class": snapshot["body_class"],
        "sidebar": snapshot["sidebar"],
        "stats": {"bytes": css_text.len(), "rules": native.rules, "assets": native.assets()},
    }))
}

/// Open `url` in the page in `mode`; the sampled styles, with the logo and used fonts saved into
/// `dir` and the native block (or the reason it failed) added.
async fn sample(
    url: &str,
    mode: &str,
    (dir, base): (&Path, &str),
    env: &Env<'_>,
    fetcher: &Fetcher<'_>,
) -> Result<Value, Error> {
    let args = json!([
        role_selectors(),
        logo_selectors(),
        highlight_classes(),
        role_selectors()["article"],
        role_selectors()["header"],
        footer_selectors()
    ]);
    let answer = sample_in_page(env.ask, url, mode, &collector(), args).await?;
    let mut sample = answer["sample"].clone();
    if !sample.is_object() {
        return Err(Error::Internal(format!("{url} gave no sample")));
    }
    sample["assets"] = assets::save_assets(&sample, dir, fetcher).await;
    if answer["native"].is_object() {
        match native_block(&answer["native"], mode, (dir, base), env, fetcher).await {
            Ok(block) => sample["native"] = block,
            Err(error) => sample["native_error"] = json!(format!("Error: {error}")),
        }
    }
    Ok(sample)
}

/// What a build is told about its spec.
struct Build<'a> {
    spec: &'a str,
    mode: &'a str,
    key: &'a str,
    url_theme: bool,
    python: &'a str,
}

/// Build the theme JSON of the spec: sample its page, derive tokens and layouts. Assets go to
/// `dir`, the build's scratch files to `work`.
async fn build_theme(
    build: &Build<'_>,
    (dir, work): (&Path, &Path),
    env: &Env<'_>,
) -> Result<Value, Error> {
    let Build {
        spec,
        mode,
        key,
        url_theme,
        python,
    } = *build;
    let fetcher = Fetcher::new(env.http, url_theme);
    let conf = if url_theme {
        Map::new()
    } else {
        let source = std::fs::read_to_string(Path::new(spec).join("conf.py")).map_err(|error| {
            Error::Internal(format!("{spec}/conf.py could not be read: {error}"))
        })?;
        sphinx::parse_conf(&source)
    };
    let (page, dropped_extensions) = if url_theme {
        (spec.to_owned(), Vec::new())
    } else {
        sphinx::page(Path::new(spec), work, python, &conf, env.ask).await?
    };
    let base = format!("{ASSET_URL}{key}/");
    let sample = sample(&page, mode, (dir, &base), env, &fetcher).await?;
    let tokens = tokens::tokens_from(&sample);
    let logo = sample["assets"]["logo"].as_str();
    let ratio = sample["assets"]["logo_ratio"].as_f64().unwrap_or(3.0);
    let (layouts, aliases) = tokens::layouts_from(&tokens, logo.map(|_| ratio));
    let mut assets = json!({"base": base, "fonts": sample["assets"]["fonts"]});
    if let Some(file) = logo {
        assets["logo"] = json!(file);
    }
    let text = |value: Option<&Value>| {
        value
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    let name = text(conf.get("project"))
        .or_else(|| text(Some(&sample["title"])))
        .unwrap_or_else(|| {
            if url_theme {
                skyde_fetch::Target::parse(spec)
                    .map(|t| t.host.to_lowercase())
                    .unwrap_or_default()
            } else {
                Path::new(spec)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default()
            }
        });
    let sampled: Map<String, Value> = sample
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(role, value)| Some((role.clone(), value.get("sel")?.clone())))
        .filter(|(_, selector)| !selector.is_null())
        .collect();
    let mut theme = json!({
        "name": name,
        "source": {"kind": "web", "spec": spec, "mode": mode, "conf": conf,
                   "dropped_extensions": dropped_extensions, "sampled": sampled},
        "stage": {"w": STAGE_W, "h": STAGE_H},
        "tokens": tokens,
        "assets": assets,
        "master": {"background": layouts["default"]["background"], "boxes": layouts["default"]["boxes"]},
        "layouts": layouts,
        "aliases": aliases,
    });
    if url_theme {
        stamp_source(&mut theme, &sample, env).await;
    }
    for member in ["native", "native_error"] {
        if !sample[member].is_null() {
            theme[member] = sample[member].clone();
        }
    }
    let dropped = fetcher.dropped();
    if !dropped.is_empty() {
        theme["assets_dropped"] = Value::Array(dropped);
    }
    Ok(theme)
}

/// Record in `theme`'s `source` the logo the build took and the site's stamp as the build read it
/// (see `stamp`); the stamp is absent when the site could not be read again.
async fn stamp_source(theme: &mut Value, sample: &Value, env: &Env<'_>) {
    let spec = theme["source"]["spec"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let logo = sample["logo"]["src"].as_str().filter(|src| !src.is_empty());
    // a fetcher of its own: what it could not read is no part of the theme's dropped assets
    let stamp = stamp::site_stamp(&Fetcher::new(env.http, true), &spec, logo).await;
    theme["source"]["logo_url"] = json!(logo);
    theme["source"]["site_stamp"] = json!(stamp);
}

/// The newest modification time (ns) in a folder's source tree, ignoring build folders; the host
/// lists the tree and owns the walk and its skip list.
async fn tree_stamp(ask: &dyn Asker, folder: &str) -> Result<u128, Error> {
    let listing = ask
        .ask(
            "host/tree_files",
            json!({"root": folder, "skip": ["_build"]}),
        )
        .await?;
    let stamp = |relative: &str| {
        std::fs::metadata(Path::new(folder).join(relative))
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |since| since.as_nanos())
    };
    Ok(array(&listing["files"])
        .iter()
        .filter_map(Value::as_str)
        .map(stamp)
        .max()
        .unwrap_or(0))
}

/// A cache key: the first 40 hex digits of the SHA-256 of `text` (the length `theme_asset`
/// accepts).
fn cache_key(text: &str) -> String {
    hex(&Sha256::digest(text.as_bytes())[..20])
}

/// `bytes` as lower-case hex.
fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

/// The mode of `opts` (light when it names none), once the cache folder and the mode are known
/// good.
fn checked_mode(opts: &ThemeOpts) -> Result<&str, Error> {
    if opts.cache.as_os_str().is_empty() {
        return Err(Error::refused(
            "the host gave the service no folder to cache built themes in",
            400,
        ));
    }
    match opts.mode.as_str() {
        "" | "light" => Ok("light"),
        "dark" => Ok("dark"),
        _ => Err(Error::refused("template_mode must be light or dark", 400)),
    }
}

/// The theme JSON of a URL or Sphinx folder, cached on disk under `<cache>/<key>/`. A cached theme
/// is returned as it is unless `opts.rebuild` asks for a fresh build.
///
/// # Errors
/// The mode or cache folder is wrong, no page is open to sample with, or the build failed; the
/// message names it.
pub async fn build_origin(
    spec: &str,
    opts: &ThemeOpts,
    env: &Env<'_>,
) -> Result<(Value, bool), Error> {
    let mode = checked_mode(opts)?;
    let url_theme = is_url(spec);
    let stamp = if url_theme {
        spec.to_owned()
    } else {
        tree_stamp(env.ask, spec).await?.to_string()
    };
    let key = cache_key(&format!("{spec}|{mode}|{stamp}|{CACHE_FORMAT}"));
    let dir = opts.cache.join(&key);
    if !opts.rebuild
        && let Ok(cached) = std::fs::read(dir.join("theme.json"))
        && let Ok(theme) = serde_json::from_slice(&cached)
    {
        return Ok((theme, true));
    }
    // the build goes into a folder of its own, which replaces the cached one only once it has
    // succeeded: a failed rebuild leaves the theme already cached in use
    let staging = opts.cache.join(format!("{key}.new-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&staging);
    let build = Build {
        spec,
        mode,
        key: &key,
        url_theme,
        python: &opts.python,
    };
    let outcome = build_into(&build, &staging, env).await;
    let theme = match outcome.and_then(|theme| publish(&staging, &dir).map(|()| theme)) {
        Ok(theme) => theme,
        Err(error) => {
            let _ = std::fs::remove_dir_all(&staging);
            return Err(error);
        }
    };
    Ok((theme, false))
}

/// Build the theme of `build` with its files and `theme.json` in the folder `staging`.
async fn build_into(build: &Build<'_>, staging: &Path, env: &Env<'_>) -> Result<Value, Error> {
    let work = staging.join("build");
    std::fs::create_dir_all(&work)
        .map_err(|e| internal("the theme's cache folder could not be made", &e))?;
    let theme = build_theme(build, (staging, &work), env).await?;
    let written = serde_json::to_vec(&theme).map_err(|e| Error::Internal(e.to_string()))?;
    std::fs::write(staging.join("theme.json"), written)
        .map_err(|e| internal("the theme could not be saved", &e))?;
    let _ = std::fs::remove_dir_all(work);
    Ok(theme)
}

/// Put the built folder `staging` in place of the cached folder `dir`.
fn publish(staging: &Path, dir: &Path) -> Result<(), Error> {
    if dir.exists() {
        std::fs::remove_dir_all(dir)
            .map_err(|e| internal("the cached theme could not be replaced", &e))?;
    }
    std::fs::rename(staging, dir).map_err(|e| internal("the theme could not be saved", &e))
}

/// An internal error saying `what` failed.
fn internal(what: &str, error: &std::io::Error) -> Error {
    Error::Internal(format!("{what}: {error}"))
}

/// Whether the site of the cached URL theme changed since it was built: its page, stylesheets
/// and logo are fetched again and compared with the stamp the build recorded. The answer is
/// `{changed: false}` (with `offline` naming why the site could not be read) or `{changed: true,
/// theme}` after a rebuild that replaced the cached theme.
///
/// # Errors
/// The mode or cache folder is wrong, or the rebuild of a changed site failed (the cached theme
/// stays).
pub async fn check(spec: &str, opts: &ThemeOpts, env: &Env<'_>) -> Result<Value, Error> {
    let mode = checked_mode(opts)?;
    let unchanged = json!({"changed": false});
    if !is_url(spec) {
        return Ok(unchanged);
    }
    let key = cache_key(&format!("{spec}|{mode}|{spec}|{CACHE_FORMAT}"));
    let Ok(cached) = std::fs::read(opts.cache.join(key).join("theme.json")) else {
        return Ok(unchanged);
    };
    let cached: Value = serde_json::from_slice(&cached).unwrap_or_default();
    let logo = cached["source"]["logo_url"].as_str();
    let Some(now) = stamp::site_stamp(&Fetcher::new(env.http, true), spec, logo).await else {
        return Ok(json!({"changed": false, "offline": format!("{spec} could not be read")}));
    };
    if cached["source"]["site_stamp"].as_str() == Some(&now) {
        return Ok(unchanged);
    }
    let fresh = ThemeOpts {
        rebuild: true,
        ..opts.clone()
    };
    let (theme, _) = build_origin(spec, &fresh, env).await?;
    Ok(json!({"changed": true, "theme": theme}))
}

/// The theme JSON of the URL or Sphinx folder `spec`, sampled by the open page, and whether it
/// came from the cache.
///
/// # Errors
/// No page is open to sample with, the site cannot be read, or the build failed; the message
/// names it.
pub async fn load(spec: &str, opts: &ThemeOpts, ctx: &Ctx) -> Result<(Value, bool), Error> {
    build_origin(
        spec,
        opts,
        &Env {
            ask: &ctx.link,
            http: &Public::system(&ctx.link),
        },
    )
    .await
}

/// `check` of the URL theme `spec` over the real network, as the open page's host allows it.
///
/// # Errors
/// As `check`.
pub async fn check_site(spec: &str, opts: &ThemeOpts, ctx: &Ctx) -> Result<Value, Error> {
    check(
        spec,
        opts,
        &Env {
            ask: &ctx.link,
            http: &Public::system(&ctx.link),
        },
    )
    .await
}

/// The host keeps the hosts the user allowed on their private network; the service asks.
impl Allowed for HostLink {
    fn hosts(&self) -> skyde_fetch::Boxed<'_, Result<BTreeSet<String>, Refused>> {
        Box::pin(async move {
            let listed = self
                .request("host/private_sites", json!({}))
                .await
                .map_err(|error| Refused(format!("the allowed private sites: {error}")))?;
            Ok(array(&listed["hosts"])
                .iter()
                .filter_map(|host| host.as_str().map(str::to_owned))
                .collect())
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap is the test's failure")]

    use std::path::PathBuf;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::fetch::tests::Canned;
    use super::*;

    /// The collector's answers recorded from Chrome on the fixture pages
    /// (`plugins/slides/tests/fixtures/record_theme_samples.py`).
    const SITE_LIGHT: &str = include_str!("../../../tests/fixtures/theme_site_light.json");
    const SITE_DARK: &str = include_str!("../../../tests/fixtures/theme_site_dark.json");
    const ICONS: &str = include_str!("../../../tests/fixtures/icons_sample.json");
    const LOGO: &[u8] = include_bytes!("../../../tests/fixtures/theme_logo.svg");
    const SITE: &str = "https://docs.example.test/";

    /// The theme `build_origin` gives, without its origin.
    async fn build(spec: &str, opts: &ThemeOpts, env: &Env<'_>) -> Result<Value, Error> {
        build_origin(spec, opts, env).await.map(|(theme, _)| theme)
    }

    /// How a played host answers.
    type Answer = Box<dyn Fn(&str, &Value) -> Result<Value, Error> + Send + Sync>;

    /// A scratch folder removed when dropped.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            static COUNT: AtomicUsize = AtomicUsize::new(0);
            let n = COUNT.fetch_add(1, Ordering::Relaxed);
            let path =
                std::env::temp_dir().join(format!("skyde-web-theme-{}-{n}", std::process::id()));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// The host as a test plays it: every request is recorded and answered by `answer`.
    struct Played<F> {
        answer: F,
        asked: Mutex<Vec<(String, Value)>>,
    }

    impl<F: Fn(&str, &Value) -> Result<Value, Error> + Send + Sync> Played<F> {
        fn new(answer: F) -> Self {
            Self {
                answer,
                asked: Mutex::default(),
            }
        }
    }

    impl<F: Fn(&str, &Value) -> Result<Value, Error> + Send + Sync> Asker for Played<F> {
        fn ask<'a>(
            &'a self,
            method: &'a str,
            params: Value,
        ) -> BoxFuture<'a, Result<Value, Error>> {
            let result = (self.answer)(method, &params);
            self.asked.lock().unwrap().push((method.to_owned(), params));
            Box::pin(async move { result })
        }
    }

    fn opts(cache: &Path, mode: &str) -> ThemeOpts {
        ThemeOpts {
            mode: mode.into(),
            python: String::new(),
            cache: cache.to_path_buf(),
            rebuild: false,
        }
    }

    fn logo_site() -> Canned {
        Canned(vec![(
            "docs.example.test/logo.svg",
            Got {
                status: 200,
                location: None,
                body: LOGO.to_vec(),
            },
        )])
    }

    /// The recorded answer for the page asked about (by mode).
    fn recorded(method: &str, params: &Value) -> Value {
        assert_eq!(method, "host/page_request");
        assert_eq!(params["kind"], "sample");
        let answer = if params["params"]["mode"] == "dark" {
            SITE_DARK
        } else {
            SITE_LIGHT
        };
        serde_json::from_str(answer).unwrap()
    }

    fn key_of(theme: &Value) -> String {
        theme["assets"]["base"]
            .as_str()
            .unwrap()
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap()
            .to_owned()
    }

    #[tokio::test]
    async fn url_kind_samples_a_page_and_downloads_logo() {
        let cache = Scratch::new();
        let host = Played::new(|m, p| Ok(recorded(m, p)));
        let http = logo_site();
        let env = Env {
            ask: &host,
            http: &http,
        };
        let light = build(SITE, &opts(&cache.0, ""), &env).await.unwrap();
        let dark = build(SITE, &opts(&cache.0, "dark"), &env).await.unwrap();
        let t = &light["tokens"];
        assert_eq!(
            [&t["--bg"], &t["--fg"], &t["--accent1"], &t["--accent2"]],
            ["#FAFAFA", "#222222", "#FFB300", "#7B1FA2"]
        );
        assert_eq!(
            (&dark["tokens"]["--bg"], &dark["tokens"]["--fg"]),
            (&json!("#101820"), &json!("#E0E0E0"))
        );
        assert_eq!(
            [&t["--font-body"], &t["--font-head"], &t["--code-bg"]],
            ["Georgia", "Courier New", "#202830"]
        );
        assert_eq!(
            [&t["--hl-keyword"], &t["--hl-string"], &t["--hl-func"]],
            ["#FF5555", "#55FF55", "#FFFF55"]
        );
        assert_eq!(
            [&t["--header-bg"], &t["--header-fg"]],
            ["#7B1FA2", "#FFFFFF"]
        );
        assert_eq!(light["assets"]["logo"], "logo.svg");
        let folder = cache.0.join(key_of(&light));
        assert_eq!(std::fs::read(folder.join("logo.svg")).unwrap(), LOGO);
        assert!(folder.join("theme.json").is_file());
        // the logo is a movable piece (a `logo` box), painted into no background
        for layout in ["default", "two-cols", "code"] {
            assert!(
                !light["layouts"][layout]["background"]
                    .as_str()
                    .unwrap()
                    .contains("<image")
            );
            assert!(
                light["layouts"][layout]["boxes"]["logo"]["w"]
                    .as_f64()
                    .unwrap()
                    > 0.0
            );
        }
        assert_eq!(
            light["master"]["boxes"]["logo"],
            light["layouts"]["default"]["boxes"]["logo"]
        );
        // the full brand band carries the logo too, and its text is drawn over the brand colour
        assert_eq!(
            light["layouts"]["title"]["boxes"]["logo"],
            light["layouts"]["default"]["boxes"]["logo"]
        );
        assert_eq!(
            light["layouts"]["title"]["boxes"]["title"]["color"],
            "#FFFFFF"
        );
        assert_eq!(light["source"]["kind"], "web");
        assert_eq!(light["name"], "docs.example.test");
        assert_eq!(light["stage"], json!({"w": 1920, "h": 1080}));
        assert_eq!(key_of(&light).len(), 40);
    }

    #[tokio::test]
    async fn the_page_is_asked_in_the_request_form_the_renders_use() {
        let cache = Scratch::new();
        let host = Played::new(|m, p| Ok(recorded(m, p)));
        let env = Env {
            ask: &host,
            http: &logo_site(),
        };
        build(SITE, &opts(&cache.0, "dark"), &env).await.unwrap();
        let asked = host.asked.lock().unwrap();
        let (method, params) = &asked[0];
        assert_eq!(method, "host/page_request");
        assert_eq!(params["kind"], "sample");
        let inner = &params["params"];
        assert_eq!(
            (&inner["url"], &inner["mode"]),
            (&json!(SITE), &json!("dark"))
        );
        assert_eq!(inner["args"].as_array().unwrap().len(), 6);
        let script = inner["script"].as_str().unwrap();
        for part in [SAMPLE_JS, DUMP_JS, SNAPSHOT_JS] {
            assert_eq!(script.matches(part).count(), 1);
        }
    }

    #[tokio::test]
    async fn second_load_reuses_the_cache_without_the_page() {
        let cache = Scratch::new();
        let http = logo_site();
        let first = {
            let host = Played::new(|m, p| Ok(recorded(m, p)));
            build(
                SITE,
                &opts(&cache.0, ""),
                &Env {
                    ask: &host,
                    http: &http,
                },
            )
            .await
            .unwrap()
        };
        let no_page = Played::new(|_, _| panic!("the page was asked"));
        let env = Env {
            ask: &no_page,
            http: &http,
        };
        assert_eq!(build(SITE, &opts(&cache.0, ""), &env).await.unwrap(), first);
        // another mode is another cache entry, and a failed build leaves nothing behind
        let refusing = Played::new(|_, _| Err(Error::refused("no editor page is open", 409)));
        let env = Env {
            ask: &refusing,
            http: &http,
        };
        let error = build(SITE, &opts(&cache.0, "dark"), &env)
            .await
            .unwrap_err();
        assert!(
            error.to_string().contains("no editor page is open"),
            "{error}"
        );
        let left: Vec<_> = std::fs::read_dir(&cache.0)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(left, [std::ffi::OsString::from(key_of(&first))]);
    }

    #[tokio::test]
    async fn a_mode_other_than_light_or_dark_and_a_missing_cache_are_refused() {
        let host = Played::new(|_, _| panic!("nothing is asked"));
        let env = Env {
            ask: &host,
            http: &logo_site(),
        };
        let cache = Scratch::new();
        let error = build(SITE, &opts(&cache.0, "purple"), &env)
            .await
            .unwrap_err();
        assert!(error.to_string().contains("light or dark"));
        let error = build(SITE, &opts(Path::new(""), "light"), &env)
            .await
            .unwrap_err();
        assert!(error.to_string().contains("no folder to cache"));
    }

    #[tokio::test]
    async fn native_header_snapshot_is_inert_and_logo_is_cached() {
        let cache = Scratch::new();
        let host = Played::new(|m, p| Ok(recorded(m, p)));
        let env = Env {
            ask: &host,
            http: &logo_site(),
        };
        let theme = build(SITE, &opts(&cache.0, ""), &env).await.unwrap();
        let (header, base) = (
            theme["native"]["header"].as_str().unwrap(),
            theme["assets"]["base"].as_str().unwrap(),
        );
        assert!(
            header.starts_with("<header") && header.contains("Docs") && header.contains("More")
        );
        for banned in [
            "<script", "<form", "<input", "<button", "<iframe", "href=", "onclick", "target=",
            "<!--",
        ] {
            assert!(!header.contains(banned), "{banned} in {header}");
        }
        let src = header
            .split("src=\"")
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap();
        assert!(src.starts_with(base));
        let cached = cache.0.join(key_of(&theme)).join(&src[base.len()..]);
        assert_eq!(std::fs::read(cached).unwrap(), LOGO);
        assert_eq!(
            theme["native"]["article"],
            json!([{"tag": "article", "class": "", "attrs": {}}])
        );
        assert!(theme["native"]["footer"].is_null());
    }

    #[tokio::test]
    async fn var_shorthand_lost_by_cssom_is_restored_from_source_text() {
        let cache = Scratch::new();
        let host = Played::new(|_, _| Ok(serde_json::from_str(ICONS).unwrap()));
        let http = Canned(vec![]);
        let env = Env {
            ask: &host,
            http: &http,
        };
        let theme = build("https://icons.example.test/", &opts(&cache.0, ""), &env)
            .await
            .unwrap();
        let css = std::fs::read_to_string(cache.0.join(key_of(&theme)).join("native.css")).unwrap();
        let body_of = |selector: &str| -> Vec<String> {
            css.split('}')
                .filter_map(|rule| rule.split_once('{'))
                .filter(|(head, _)| head.trim() == selector)
                .map(|(_, body)| body.to_owned())
                .collect()
        };
        let before = |body: &str, first: &str, second: &str| {
            body.find(first).unwrap() < body.find(second).unwrap()
        };
        // the shorthand comes first, as in the source
        assert!(before(
            &body_of(".docs-native .x::after")[0],
            "font: var(--fa)",
            "font-weight: 900"
        ));
        assert!(!css.contains("font-family: ;"));
        // a longhand that is not a `font-` one broke it too
        assert!(before(
            &body_of(".docs-native .w::after")[0],
            "font: var(--fa)",
            "line-height"
        ));
        // two different values for one property: left alone
        let ambiguous = body_of(".docs-native .y::before");
        assert!(!ambiguous.is_empty() && ambiguous.iter().all(|b| !b.contains("font:")));
        // no empty longhand survives
        assert!(
            !css.split(['{', '}'])
                .any(|body| body.split(';').any(|d| d.trim().ends_with(':')))
        );
    }

    /// The tiny Sphinx project of the fixtures, built once, and what Chrome recorded on its index.
    fn sphinx_project() -> (PathBuf, Played<Answer>) {
        let project =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/sphinx_project");
        let project = project.canonicalize().unwrap();
        let html = file_url(&project.join("_build/html"));
        let text =
            include_str!("../../../tests/fixtures/sphinx_sample.json").replace("@FIXTURE@", &html);
        let recorded: Value = serde_json::from_str(&text).unwrap();
        let answer: Answer = Box::new(move |method, params| match method {
            "host/tree_files" => Ok(json!({"files": ["conf.py", "index.rst"]})),
            // the rules of the sheets the page could not read, dumped by the page from their text
            "host/page_request" if params["params"]["url"] == "about:blank" => {
                Ok(recorded["dumps"].clone())
            }
            "host/page_request" => Ok(recorded["answer"].clone()),
            other => panic!("unexpected host request {other}"),
        });
        (project, Played::new(answer))
    }

    #[tokio::test]
    async fn native_block_of_a_built_sphinx_folder() {
        let cache = Scratch::new();
        let (project, host) = sphinx_project();
        let http = Canned(vec![]);
        let env = Env {
            ask: &host,
            http: &http,
        };
        let spec = project.to_string_lossy();
        let theme = build(&spec, &opts(&cache.0, ""), &env).await.unwrap();
        // the project is built already: no build is asked for, and the sheets come from its files
        assert!(
            host.asked
                .lock()
                .unwrap()
                .iter()
                .all(|(method, _)| method != "host/run_local")
        );
        assert_eq!(theme["name"], "Tiny Docs");
        assert_eq!(theme["source"]["conf"]["html_theme"], "alabaster");
        let sampled = theme["source"]["sampled"].as_object().unwrap();
        for role in ["article", "h1", "link", "pre"] {
            assert!(sampled.contains_key(role), "{role}");
        }
        let t = &theme["tokens"];
        let highlights =
            ["--hl-keyword", "--hl-string", "--hl-number", "--hl-comment"].map(|k| t[k].clone());
        let distinct: std::collections::HashSet<String> =
            highlights.iter().map(Value::to_string).collect();
        assert_eq!(distinct.len(), 4);
        assert!(t["--hl-func"].is_string() && t["--hl-type"].is_string());
        assert!(t["--font-code"].is_string() && t["--code-bg"].as_str().unwrap().starts_with('#'));
        assert_eq!(t["--bg"], "#FFFFFF");
        assert_eq!(theme["stage"], json!({"w": 1920, "h": 1080}));
        let layouts: Vec<&str> = theme["layouts"]
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(layouts, ["title", "default", "two-cols", "code", "section"]);
        let folder = cache.0.join(key_of(&theme));
        assert!(!std::fs::read_dir(&folder).unwrap().any(|e| {
            e.unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with("build-")
        }));
        let native = &theme["native"];
        let css = std::fs::read_to_string(folder.join(native["css"].as_str().unwrap())).unwrap();
        // every rule is scoped under the native root, and html/body/:root became the root itself
        let rules: Vec<&str> = css
            .split('}')
            .filter_map(|r| r.split_once('{'))
            .map(|(head, _)| head.trim())
            .collect();
        let styled: Vec<&&str> = rules
            .iter()
            .filter(|h| !h.is_empty() && !h.starts_with('@') && !h.starts_with("0%"))
            .collect();
        assert!(styled.len() > 100);
        for head in styled {
            for part in native::split_top(head, ',') {
                let part = part.trim();
                assert!(
                    part.starts_with(".docs-native")
                        || part.ends_with('%')
                        || part == "from"
                        || part == "to",
                    "{part}"
                );
            }
        }
        assert!(
            !css.contains("file://") && !css.contains("http"),
            "no remote address stays"
        );
        assert_eq!(native["stats"]["bytes"], css.len());
        assert!(native["stats"]["rules"].as_u64().unwrap() > 100);
        assert_eq!(
            native["article"][3],
            json!({"tag": "div", "class": "body", "attrs": {"role": "main"}})
        );
        assert!(native["footer"].is_string() && native["header"].is_null());
    }

    #[tokio::test]
    async fn synthetic_retry_drops_non_look_extensions() {
        let root = Scratch::new();
        let (proj, work) = (root.0.join("proj"), root.0.join("work"));
        std::fs::create_dir_all(&proj).unwrap();
        std::fs::create_dir_all(&work).unwrap();
        let conf = "extensions = [\"no_such_extension_xyz\", \"sphinx_book_theme\"]\n\
                    html_theme = \"sphinx_book_theme\"\n";
        std::fs::write(proj.join("conf.py"), conf).unwrap();
        // the first build fails on the missing extension; the retry keeps the look-affecting one
        let host = Played::new(|method, params| {
            assert_eq!(method, "host/run_local");
            let args: Vec<&str> = params["args"]
                .as_array()
                .unwrap()
                .iter()
                .map(|a| a.as_str().unwrap())
                .collect();
            if args.contains(&"-D") {
                assert!(args.contains(&"extensions=sphinx_book_theme"), "{args:?}");
                Ok(json!({"code": 0, "stdout": "", "stderr": ""}))
            } else {
                Ok(
                    json!({"code": 2, "stdout": "", "stderr": "Extension error: no_such_extension_xyz"}),
                )
            }
        });
        let parsed = sphinx::parse_conf(conf);
        let (url, dropped) = sphinx::synthetic(&proj, &work, "/py/python", &parsed, &host)
            .await
            .unwrap();
        assert_eq!(dropped, ["no_such_extension_xyz"]);
        assert!(url.starts_with("file://") && url.ends_with("/html/index.html"));
        let asked = host.asked.lock().unwrap();
        assert_eq!(asked.len(), 2);
        assert_eq!(asked[0].1["python"], "/py/python");
        assert_eq!(asked[0].1["timeout"], 180);
    }

    #[tokio::test]
    async fn a_build_that_fails_twice_says_why_and_a_prebuilt_folder_is_sampled_as_it_is() {
        let root = Scratch::new();
        let (proj, work) = (root.0.join("proj"), root.0.join("work"));
        std::fs::create_dir_all(proj.join("_build/html")).unwrap();
        std::fs::create_dir_all(&work).unwrap();
        std::fs::write(proj.join("conf.py"), "").unwrap();
        std::fs::write(proj.join("_build/html/index.html"), "x").unwrap();
        let never = Played::new(|_, _| panic!("no build runs"));
        let (url, dropped) = sphinx::page(&proj, &work, "", &Map::new(), &never)
            .await
            .unwrap();
        assert!(url.ends_with("/_build/html/index.html") && dropped.is_empty());
        std::fs::remove_file(proj.join("_build/html/index.html")).unwrap();
        let failing = Played::new(|_, _| Ok(json!({"code": 1, "stderr": "line1\nboom"})));
        let error = sphinx::page(&proj, &work, "", &Map::new(), &failing)
            .await
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("sphinx build failed: line1 | boom"),
            "{error}"
        );
    }

    #[test]
    fn a_file_url_encodes_what_a_browser_would() {
        assert_eq!(
            file_url(Path::new("/a b/c%d/é.html")),
            "file:///a%20b/c%25d/%C3%A9.html"
        );
    }

    fn logo_site_with(body: &[u8]) -> Canned {
        Canned(vec![(
            "docs.example.test/logo.svg",
            Got {
                status: 200,
                location: None,
                body: body.to_vec(),
            },
        )])
    }

    #[tokio::test]
    async fn a_rebuild_ignores_the_cached_theme_and_a_plain_load_keeps_it() {
        let cache = Scratch::new();
        let host = Played::new(|m, p| Ok(recorded(m, p)));
        let first = Env {
            ask: &host,
            http: &logo_site(),
        };
        let cached = build(SITE, &opts(&cache.0, ""), &first).await.unwrap();
        // the site's logo changed: a plain load still gives the cached theme, no page is sampled
        let changed = Env {
            ask: &host,
            http: &logo_site_with(b"<svg xmlns='http://www.w3.org/2000/svg'/>"),
        };
        let again = build(SITE, &opts(&cache.0, ""), &changed).await.unwrap();
        assert_eq!(again, cached);
        assert_eq!(host.asked.lock().unwrap().len(), 1);
        let rebuild = ThemeOpts {
            rebuild: true,
            ..opts(&cache.0, "")
        };
        let fresh = build(SITE, &rebuild, &changed).await.unwrap();
        assert_eq!(host.asked.lock().unwrap().len(), 2);
        let folder = cache.0.join(key_of(&fresh));
        assert_eq!(
            std::fs::read(folder.join("logo.svg")).unwrap(),
            b"<svg xmlns='http://www.w3.org/2000/svg'/>"
        );
        // the new theme is the cached one from now on, and no build folder is left behind
        let loaded = build(SITE, &opts(&cache.0, ""), &first).await.unwrap();
        assert_eq!(loaded, fresh);
        assert_eq!(std::fs::read_dir(&cache.0).unwrap().count(), 1);
    }

    #[tokio::test]
    async fn a_rebuild_that_fails_leaves_the_cached_theme_in_use() {
        let cache = Scratch::new();
        let host = Played::new(|m, p| Ok(recorded(m, p)));
        let env = Env {
            ask: &host,
            http: &logo_site(),
        };
        let cached = build(SITE, &opts(&cache.0, ""), &env).await.unwrap();
        let broken = Played::new(|_, _| Err(Error::Internal("the site is down".into())));
        let rebuild = ThemeOpts {
            rebuild: true,
            ..opts(&cache.0, "")
        };
        let error = build(
            SITE,
            &rebuild,
            &Env {
                ask: &broken,
                http: &logo_site(),
            },
        )
        .await
        .unwrap_err();
        assert!(error.to_string().contains("the site is down"), "{error}");
        let folder = cache.0.join(key_of(&cached));
        assert_eq!(std::fs::read(folder.join("logo.svg")).unwrap(), LOGO);
        assert_eq!(
            build(SITE, &opts(&cache.0, ""), &env).await.unwrap(),
            cached
        );
        assert_eq!(std::fs::read_dir(&cache.0).unwrap().count(), 1);
    }

    /// The site's page, its stylesheet and its logo as a GET answers them.
    fn live_site(css: &'static str, page_status: u16) -> Canned {
        let got = |status, body: &[u8]| Got {
            status,
            location: None,
            body: body.to_vec(),
        };
        Canned(vec![
            ("docs.example.test/logo.svg", got(200, LOGO)),
            ("docs.example.test/a.css", got(200, css.as_bytes())),
            (
                "docs.example.test/",
                got(
                    page_status,
                    b"<html><link rel=\"stylesheet\" href=\"/a.css\"><p>x</p></html>",
                ),
            ),
        ])
    }

    #[tokio::test]
    async fn a_check_rebuilds_only_a_site_whose_page_or_stylesheet_changed() {
        let cache = Scratch::new();
        let host = Played::new(|m, p| Ok(recorded(m, p)));
        let old = live_site("a{color:red}", 200);
        let built = build(
            SITE,
            &opts(&cache.0, ""),
            &Env {
                ask: &host,
                http: &old,
            },
        )
        .await
        .unwrap();
        assert!(built["source"]["site_stamp"].is_string());
        assert_eq!(
            built["source"]["logo_url"],
            "https://docs.example.test/logo.svg"
        );
        let asked = || host.asked.lock().unwrap().len();
        let (before, run) = (asked(), opts(&cache.0, ""));
        // the same site: nothing is sampled or built
        let same = check(
            SITE,
            &run,
            &Env {
                ask: &host,
                http: &old,
            },
        )
        .await
        .unwrap();
        assert_eq!(same, json!({"changed": false}));
        assert_eq!(asked(), before);
        // the site's stylesheet changed: the theme is built again and is the cached one from now on
        let new = live_site("a{color:blue}", 200);
        let env = Env {
            ask: &host,
            http: &new,
        };
        let changed = check(SITE, &run, &env).await.unwrap();
        assert_eq!(changed["changed"], true);
        assert_ne!(
            changed["theme"]["source"]["site_stamp"],
            built["source"]["site_stamp"]
        );
        assert_eq!(asked(), before + 1);
        assert_eq!(
            check(SITE, &run, &env).await.unwrap(),
            json!({"changed": false})
        );
        assert_eq!(build(SITE, &run, &env).await.unwrap(), changed["theme"]);
    }

    #[tokio::test]
    async fn a_check_of_a_site_that_cannot_be_read_keeps_the_cached_theme() {
        let cache = Scratch::new();
        let host = Played::new(|m, p| Ok(recorded(m, p)));
        let up = live_site("a{color:red}", 200);
        let run = opts(&cache.0, "");
        let built = build(
            SITE,
            &run,
            &Env {
                ask: &host,
                http: &up,
            },
        )
        .await
        .unwrap();
        let down = live_site("a{color:blue}", 503);
        let answer = check(
            SITE,
            &run,
            &Env {
                ask: &host,
                http: &down,
            },
        )
        .await
        .unwrap();
        assert_eq!(answer["changed"], false);
        assert!(answer["offline"].as_str().unwrap().contains(SITE));
        assert_eq!(host.asked.lock().unwrap().len(), 1);
        let env = Env {
            ask: &host,
            http: &up,
        };
        assert_eq!(build(SITE, &run, &env).await.unwrap(), built);
    }

    #[tokio::test]
    async fn a_theme_takes_the_logo_of_its_mode_and_its_box_has_that_logos_ratio() {
        // the sampler answers with the logo drawn in the mode: square in light, wide in dark
        let host = Played::new(|method, params| {
            let mut answer = recorded(method, params);
            let (src, w) = if params["params"]["mode"] == "dark" {
                ("dark.svg", 300)
            } else {
                ("light.svg", 100)
            };
            answer["sample"]["logo"] =
                json!({"src": format!("https://docs.example.test/{src}"), "w": w, "h": 100});
            Ok(answer)
        });
        let file = |name: &'static str, body: &[u8]| {
            (
                name,
                Got {
                    status: 200,
                    location: None,
                    body: body.to_vec(),
                },
            )
        };
        let square: &[u8] = b"<svg xmlns='http://www.w3.org/2000/svg'><!--square--></svg>";
        let wide: &[u8] = b"<svg xmlns='http://www.w3.org/2000/svg'><!--wide--></svg>";
        let http = Canned(vec![
            file("docs.example.test/light.svg", square),
            file("docs.example.test/dark.svg", wide),
        ]);
        let cache = Scratch::new();
        let env = Env {
            ask: &host,
            http: &http,
        };
        for (mode, bytes, ratio) in [("light", square, 1.0), ("dark", wide, 3.0)] {
            let theme = build(SITE, &opts(&cache.0, mode), &env).await.unwrap();
            let saved = cache.0.join(key_of(&theme)).join("logo.svg");
            assert_eq!(std::fs::read(saved).unwrap(), bytes, "{mode} logo file");
            // the box's width over its height, in stage pixels, is the picture's ratio
            let logo = &theme["layouts"]["default"]["boxes"]["logo"];
            let drawn =
                logo["w"].as_f64().unwrap() * 1920.0 / (logo["h"].as_f64().unwrap() * 1080.0);
            assert!(
                (drawn / ratio - 1.0).abs() < 0.01,
                "{mode}: {drawn} for {ratio}"
            );
        }
    }

    #[tokio::test]
    async fn the_origin_of_a_theme_says_whether_the_cache_answered() {
        let cache = Scratch::new();
        let host = Played::new(|m, p| Ok(recorded(m, p)));
        let env = Env {
            ask: &host,
            http: &logo_site(),
        };
        let run = opts(&cache.0, "");
        assert!(!build_origin(SITE, &run, &env).await.unwrap().1);
        assert!(build_origin(SITE, &run, &env).await.unwrap().1);
        let rebuild = ThemeOpts {
            rebuild: true,
            ..run
        };
        assert!(!build_origin(SITE, &rebuild, &env).await.unwrap().1);
    }
}
