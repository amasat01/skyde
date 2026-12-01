//! Deck themes: building one, the trust a code-running one needs, and its cached files.
//!
//! A theme that builds by running code on this machine (a Sphinx folder, a URL rendered by the open
//! page) is built only after the user confirmed it. The host keeps the confirmations and hashes
//! the template folder; this module asks it through `host/trust_check` and `host/trust_grant`.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, PoisonError};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Map, Value, json};
use skyde_service::Error;

use crate::Ctx;
use crate::deckfile::deck_frontmatter;
use crate::documents::deck_path;
use crate::paths::{realpath, relpath, text};
use crate::pytext::{self, is_word, member};
use crate::references::read_text;
use crate::themes::{ThemeOpts, check_theme, is_powerpoint_file, is_url, load_theme};

/// The file types a built theme serves.
const THEME_ASSET_EXT: [&str; 9] = [
    "png", "jpg", "jpeg", "gif", "svg", "webp", "woff2", "woff", "css",
];

/// The `(deck, template)` pairs the user answered "Not now" to during this run.
static DECLINED: LazyLock<Mutex<HashSet<(String, String)>>> = LazyLock::new(Mutex::default);

/// A theme build that runs code on this machine.
struct ThemeRun {
    /// The template as the deck names it.
    template: String,
    /// The interpreter that runs it: one the host listed, else "" (the host's own default).
    python: String,
    /// What the user is shown they are trusting.
    command: String,
    /// The folder the code loads from (empty for a URL).
    root: String,
}

/// The theme-picking front matter keys: the template, its mode and the interpreter the deck asks for.
struct Keys<'a> {
    template: &'a str,
    mode: Option<&'a str>,
    python: Option<&'a str>,
    /// Build the theme afresh, ignoring a cached copy (a request's `rebuild`).
    rebuild: bool,
}

impl<'a> Keys<'a> {
    /// The keys of a request `{template, mode?, python?}`.
    fn of_request(params: &'a Value) -> Result<Self, Error> {
        let optional = |key: &str| -> Result<Option<&'a str>, Error> {
            params
                .get(key)
                .filter(|v| !v.is_null())
                .map(pytext::string)
                .transpose()
        };
        Ok(Self {
            template: optional("template")?.unwrap_or_default(),
            mode: optional("mode")?,
            python: optional("python")?,
            rebuild: params["rebuild"].as_bool().unwrap_or(false),
        })
    }

    /// The keys a deck's own front matter holds.
    fn of_front_matter(meta: &'a Map<String, Value>) -> Self {
        let get = |key: &str| meta.get(key).and_then(Value::as_str);
        Self {
            template: get("template").unwrap_or_default(),
            mode: get("template_mode"),
            python: get("template_python"),
            rebuild: false,
        }
    }
}

/// The run a theme `keys` name for the deck file `deck` makes, when it runs code.
///
/// The interpreter is the deck's `template_python` only when the host listed it, because a deck
/// file must not make us run an arbitrary program; otherwise it is "", the host's default.
async fn theme_run(ctx: &Ctx, deck: &Path, keys: &Keys<'_>) -> Result<Option<ThemeRun>, Error> {
    let spec = keys.template;
    if spec.is_empty() {
        return Ok(None);
    }
    let mut python = String::new();
    if let Some(asked) = keys.python.filter(|asked| !asked.is_empty()) {
        let listed = ctx.link.request("host/pythons", json!({})).await?;
        if listed["pythons"]
            .as_array()
            .is_some_and(|all| all.iter().any(|p| p.as_str() == Some(asked)))
        {
            asked.clone_into(&mut python);
        }
    }
    if is_url(spec) {
        return Ok(Some(ThemeRun {
            template: spec.to_owned(),
            python,
            command: format!("the open page loads {spec}"),
            root: String::new(),
        }));
    }
    let folder = deck.parent().unwrap_or(Path::new("")).join(spec);
    if !folder.join("conf.py").is_file() {
        return Ok(None);
    }
    let shown = if python.is_empty() {
        "the default Python"
    } else {
        python.as_str()
    };
    let command = format!(
        "{shown} -m sphinx -b html (runs the conf.py and extensions of {spec}), then the open page samples the result"
    );
    Ok(Some(ThemeRun {
        template: spec.to_owned(),
        python,
        command,
        root: text(&folder),
    }))
}

/// The parameters of a `host/trust_*` request for `run` on the deck file `deck`.
///
/// `template` replaces the run's own value when the deck names it differently (a copied deck).
fn trust_request(deck: &str, run: &ThemeRun, template: Option<&str>) -> Value {
    json!({
        "deck": deck,
        "template": template.filter(|t| !t.is_empty()).unwrap_or(&run.template),
        "python": run.python,
        "root": run.root,
    })
}

/// True when the host has the user's confirmation for `run` on `deck`.
async fn is_trusted(ctx: &Ctx, deck: &str, run: &ThemeRun) -> Result<bool, Error> {
    let answer = ctx
        .link
        .request("host/trust_check", trust_request(deck, run, None))
        .await?;
    Ok(answer["trusted"].as_bool().unwrap_or(false))
}

/// The theme part of a theme reply for the theme-picking `keys` of the deck file `deck`.
///
/// It is `{theme}` or `{theme_error}`, and `{theme: null, theme_untrusted}` until the user trusts
/// the template.
async fn theme_of(ctx: &Ctx, deck: &Path, keys: &Keys<'_>) -> Result<Map<String, Value>, Error> {
    let mut reply = Map::new();
    if keys.template.is_empty() {
        return Ok(reply);
    }
    // no run: the template runs no code, so no confirmation is needed
    let run = theme_run(ctx, deck, keys).await?;
    if let Some(run) = &run
        && !is_trusted(ctx, &text(deck), run).await?
    {
        let declined = DECLINED
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(&(text(deck), run.template.clone()));
        reply.insert("theme".into(), Value::Null);
        reply.insert(
            "theme_untrusted".into(),
            json!({
                "template": run.template, "python": run.python, "command": run.command,
                "declined": declined,
            }),
        );
        return Ok(reply);
    }
    let opts = ThemeOpts {
        mode: keys.mode.unwrap_or_default().to_owned(),
        python: run.map(|run| run.python).unwrap_or_default(),
        cache: ctx.cache.clone(),
        rebuild: keys.rebuild,
    };
    let base = deck.parent().unwrap_or(Path::new(""));
    // a failed build is the theme's answer: the deck still opens
    match load_theme(keys.template, base, &opts, ctx).await {
        Ok((theme, cached)) => {
            reply.insert("cached".into(), Value::Bool(cached));
            reply.insert("theme".into(), theme)
        }
        Err(e) => reply.insert("theme_error".into(), Value::from(e.to_string())),
    };
    Ok(reply)
}

/// The folders whose templates a deck in `base` is offered: its own and the workspace's.
///
/// `assets/` is listed with each because a template copied in from outside lands there.
fn template_folders(base: &Path, root: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = Vec::new();
    for folder in [base, root] {
        for sub in [folder.to_path_buf(), folder.join("assets")] {
            if sub.is_dir() && !found.contains(&sub) {
                found.push(sub);
            }
        }
    }
    found
}

/// The `.pptx` file the template `spec` names for a deck in `base`: the path as the deck writes it,
/// relative to the deck's folder, the way the slide view reads it (`themes::load_theme`). This is
/// the one rule of what template a deck takes, which the .pptx export follows too.
///
/// # Errors
/// No such file (400); the message names the template and the folder it was looked for from.
pub(crate) fn named_template(spec: &str, base: &Path) -> Result<PathBuf, Error> {
    let named = realpath(&base.join(spec));
    if named.is_file() {
        return Ok(named);
    }
    Err(Error::refused(
        format!(
            "template {spec}: no such file from the deck's folder {}",
            base.display()
        ),
        400,
    ))
}

/// `slides/templates {path?}`: `{templates: [{template, runs_code}]}` a deck can name.
///
/// They are the `PowerPoint` files (`.pptx`, `.potx`) and Sphinx folders (a folder holding
/// conf.py) of the folder of deck `path` (the workspace folder without one) and of the workspace
/// folder, each with its `assets/` folder: what `load_theme` accepts that lies in the workspace. `template` is the value to write
/// into the deck, relative to its folder; `runs_code` is true when building it needs the user's
/// trust.
///
/// # Errors
/// The deck is not in the workspace (404), or a folder cannot be listed.
pub fn templates(params: &Value, ctx: &Ctx) -> Result<Value, Error> {
    let root = realpath(Path::new(&ctx.workspace));
    let wanted = params
        .get("path")
        .filter(|path| !path.is_null() && path.as_str() != Some(""));
    let base = match wanted {
        Some(path) => deck_path(&ctx.workspace, path)?
            .parent()
            .unwrap_or(Path::new(""))
            .to_path_buf(),
        None => root.clone(),
    };
    let mut out = Vec::new();
    for folder in template_folders(&base, &root) {
        let listing = std::fs::read_dir(&folder)
            .map_err(|e| Error::Internal(format!("{}: {e}", folder.display())))?;
        let mut names: Vec<String> = listing
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        for name in names {
            let full = folder.join(&name);
            let runs_code = full.join("conf.py").is_file();
            let is_powerpoint = is_powerpoint_file(&full) && full.is_file();
            if !name.starts_with('.') && (runs_code || is_powerpoint) {
                out.push(json!({"template": relpath(&full, &base), "runs_code": runs_code}));
            }
        }
    }
    Ok(json!({"templates": out}))
}

/// `slides/theme {path, template, mode?, python?}`: the theme for those keys of deck `path`.
///
/// The answer is `{theme, cached}` (`cached`: the theme came from the cache of built web themes),
/// `{theme_error}`, or `{theme: null, theme_untrusted: {template, python,
/// command, declined}}` until the user trusts a template that runs code.
///
/// # Errors
/// The deck is not in the workspace, or the host refused a request.
pub async fn theme(params: &Value, ctx: &Ctx) -> Result<Value, Error> {
    let deck = deck_path(&ctx.workspace, &params["path"])?;
    let mut reply = Map::new();
    reply.insert("theme".into(), Value::Null);
    reply.extend(theme_of(ctx, &deck, &Keys::of_request(params)?).await?);
    Ok(Value::Object(reply))
}

/// `slides/theme_check {path, template, mode?}`: whether the site of a URL template changed since
/// its cached theme was built. `{changed: false}` (with `offline` when the site could not be
/// read), or `{changed: true, theme}` once the theme was built again.
///
/// # Errors
/// The deck is not in the workspace, the template is not a URL, or the rebuild failed.
pub async fn theme_check(params: &Value, ctx: &Ctx) -> Result<Value, Error> {
    deck_path(&ctx.workspace, &params["path"])?;
    let keys = Keys::of_request(params)?;
    if !is_url(keys.template) {
        return Err(Error::refused(
            "only a web address template has a site to check",
            400,
        ));
    }
    let opts = ThemeOpts {
        mode: keys.mode.unwrap_or_default().to_owned(),
        cache: ctx.cache.clone(),
        ..ThemeOpts::default()
    };
    check_theme(keys.template, &opts, ctx).await
}

/// `slides/trust {path, template, python?, decline?}`: the user's answer about a template.
///
/// Trusting lets deck `path` build that template by running code on this machine; `decline` ("Not
/// now") is remembered until the service stops. A template that runs no code is refused (400).
///
/// # Errors
/// The template runs no code (400), or the host refused the grant.
pub async fn trust(params: &Value, ctx: &Ctx) -> Result<Value, Error> {
    let deck = deck_path(&ctx.workspace, &params["path"])?;
    let Some(run) = theme_run(ctx, &deck, &Keys::of_request(params)?).await? else {
        return Err(Error::refused("that template runs no code", 400));
    };
    let key = (text(&deck), run.template.clone());
    if params["decline"].as_bool().unwrap_or(false) {
        DECLINED
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key);
    } else {
        DECLINED
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&key);
        ctx.link
            .request("host/trust_grant", trust_request(&text(&deck), &run, None))
            .await?;
    }
    Ok(json!({"ok": true}))
}

/// `slides/carry_trust {path, to}`: give the deck file `to`, a copy of `path`, its trust.
///
/// The copy gets it when `path` has it for its template; the template folder is copied byte for
/// byte, so the confirmation covers the same code. The grant names the copy's own `template`
/// value (it differs when the template was copied from outside the deck's folder). A template that
/// runs no code or was never trusted gives nothing to carry.
///
/// # Errors
/// A deck cannot be read, or the host refused a request.
pub async fn carry_trust(params: &Value, ctx: &Ctx) -> Result<Value, Error> {
    let deck = deck_path(&ctx.workspace, &params["path"])?;
    let meta = deck_frontmatter(&read_text(&deck)?);
    let run = theme_run(ctx, &deck, &Keys::of_front_matter(&meta)).await?;
    if let Some(run) = run
        && is_trusted(ctx, &text(&deck), &run).await?
    {
        let copy = pytext::string(member(params, "to")?)?;
        let copy_meta = deck_frontmatter(&read_text(Path::new(copy))?);
        let template = member(&Value::Object(copy_meta), "template")?
            .as_str()
            .map(str::to_owned);
        ctx.link
            .request(
                "host/trust_grant",
                trust_request(copy, &run, template.as_deref()),
            )
            .await?;
    }
    Ok(json!({}))
}

/// The media type of a theme file by its extension.
fn media_type(ext: &str) -> &'static str {
    match ext {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "webp" => "image/webp",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "css" => "text/css",
        _ => "application/octet-stream",
    }
}

/// `slides/theme_asset {path: "<hash>/<file>"}`: the bytes of a file of a built theme.
///
/// Answers `{bytes, type}`. Both parts are matched against strict patterns and a file-type
/// allow-list, so a request never leaves the cache folder; anything else is a 404.
///
/// # Errors
/// There is no such theme file (404).
pub fn theme_asset(params: &Value, ctx: &Ctx) -> Result<Value, Error> {
    let asked = pytext::str_of(&params["path"]);
    let parts: Vec<&str> = asked.split('/').collect();
    if let [key, name] = parts[..] {
        let found = ctx.cache.join(key).join(name);
        let ext = name.rsplit_once('.').map(|(_, ext)| ext.to_lowercase());
        let is_key = key.len() == 40 && key.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        if is_key
            && is_theme_file_name(name)
            && ext.is_some_and(|ext| THEME_ASSET_EXT.contains(&ext.as_str()))
            && found.is_file()
        {
            let bytes = std::fs::read(&found)
                .map_err(|e| Error::Internal(format!("{}: {e}", found.display())))?;
            let ext = name
                .rsplit_once('.')
                .map_or("", |(_, ext)| ext)
                .to_lowercase();
            return Ok(json!({"bytes": STANDARD.encode(bytes), "type": media_type(&ext)}));
        }
    }
    Err(Error::refused("no such theme file", 404))
}

/// True for a name of 1 to 60 word characters or hyphens, a dot and an extension of 2 to 5 letters
/// or digits.
fn is_theme_file_name(name: &str) -> bool {
    let Some((stem, ext)) = name.rsplit_once('.') else {
        return false;
    };
    (1..=60).contains(&stem.chars().count())
        && stem.chars().all(|c| is_word(c) || c == '-')
        && (2..=5).contains(&ext.len())
        && ext.bytes().all(|b| b.is_ascii_alphanumeric())
}
