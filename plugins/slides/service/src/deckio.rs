//! The open deck as the service reads and writes it: text, outputs, comments, assets, includes.
//!
//! Every path is relative to the workspace folder the host gave at the handshake. Reads are
//! direct; every write goes through the host (`host/write_file`), which holds the workspace lock
//! and keeps its mirror and watchers in step. A file's version is the SHA-256 of its bytes, the
//! hash the host compares a write's `base` with.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use skyde_service::Error;

use crate::Ctx;
use crate::deckfile::deck_frontmatter;
use crate::documents::{deck_path, sidecars};
use crate::paths::{basename, dirname, is_inside, realpath, relpath, text};
use crate::pytext::{self, b64decode, dumps, is_word, member};

/// Suffixes `-1` ... `-999` tried before an asset name is given up on.
const MAX_NAME_TRIES: usize = 1000;
/// The largest included deck the page will splice in (1 MB).
const MAX_INCLUDE: u64 = 1 << 20;
/// The asset kinds a deck takes.
const UPLOAD_EXT: [&str; 9] = [
    "gif", "jpeg", "jpg", "mov", "mp4", "png", "svg", "webm", "webp",
];

/// The version of bytes: their SHA-256 as hex.
fn version_of_bytes(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// The version of the file `full`, or none while it does not exist.
///
/// # Errors
/// The file exists and cannot be read.
pub fn version_of(full: &Path) -> Result<Option<String>, Error> {
    match fs::read(full) {
        Ok(bytes) => Ok(Some(version_of_bytes(&bytes))),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(failed(full, &e)),
    }
}

fn failed(path: &Path, e: &std::io::Error) -> Error {
    Error::Internal(format!("{}: {e}", path.display()))
}

/// Write `data` to `full` through the host unless the file differs from `base`.
///
/// `base` is the version read (none: the file must not exist). A changed file is the refusal 409
/// "changed on disk"; any other refusal of the host keeps its status.
///
/// # Errors
/// The host refused the write.
pub async fn write(
    ctx: &Ctx,
    full: &Path,
    data: Written<'_>,
    base: Option<&str>,
) -> Result<Value, Error> {
    let relative = relpath(full, &realpath(Path::new(&ctx.workspace)));
    let mut params = json!({"path": relative, "base": base});
    match data {
        Written::Bytes(bytes) => params["bytes"] = Value::from(STANDARD.encode(bytes)),
        Written::Text(body) => params["text"] = Value::from(body),
    }
    match ctx.link.request("host/write_file", params).await {
        Ok(mut answer) => Ok(answer["hash"].take()),
        Err(Error::Refused {
            status: Some(409), ..
        }) => Err(Error::refused("changed on disk", 409)),
        Err(Error::Refused { message, status }) => Err(Error::refused(
            message,
            status.filter(|s| *s != 0).unwrap_or(502),
        )),
        Err(other) => Err(Error::refused(other.to_string(), 502)),
    }
}

/// What a write puts in a file.
pub enum Written<'a> {
    /// Text, written as UTF-8.
    Text(&'a str),
    /// Raw bytes.
    Bytes(&'a [u8]),
}

/// The save rule for `full`: `sent` is its current version, or "new" while it does not exist.
///
/// Returns the version the host must find as the write's base.
///
/// # Errors
/// No version was sent, or it is not the file's (409).
pub fn need_version(sent: &Value, full: &Path) -> Result<Option<String>, Error> {
    if sent.is_null() {
        return Err(Error::refused("version required", 409));
    }
    let current = version_of(full)?;
    if sent.as_str() != Some(current.as_deref().unwrap_or("new")) {
        return Err(Error::refused("changed on disk", 409));
    }
    Ok(current)
}

/// The JSON object in the file `full` and its version; an empty object and no version when the
/// file does not exist.
///
/// # Errors
/// The file cannot be read or does not hold an object; the message says what is wrong.
pub fn read_object(full: &Path) -> Result<(Map<String, Value>, Option<String>), String> {
    let raw = match fs::read(full) {
        Ok(raw) => raw,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok((Map::new(), None)),
        Err(e) => return Err(e.to_string()),
    };
    match serde_json::from_slice::<Value>(&raw) {
        Ok(Value::Object(object)) => Ok((object, Some(version_of_bytes(&raw)))),
        Ok(_) => Err("not an object".to_owned()),
        Err(e) => Err(e.to_string()),
    }
}

/// `slides/deck {path}`: `{path, dir, text, outputs, version, frontmatter, warning?}`.
///
/// A broken outputs sidecar only yields a `warning`; the text is still returned so work is never
/// blocked by a cache file.
///
/// # Errors
/// The deck is not in the workspace or cannot be read.
pub fn deck(params: &Value, ctx: &Ctx) -> Result<Value, Error> {
    let full = deck_path(&ctx.workspace, member(params, "path")?)?;
    let raw = fs::read(&full).map_err(|e| failed(&full, &e))?;
    let mut reply = Map::new();
    match read_object(&sidecars(&full)?.0) {
        Ok((outputs, _)) => reply.insert("outputs".into(), Value::Object(outputs)),
        Err(why) => {
            reply.insert("outputs".into(), json!({}));
            reply.insert(
                "warning".into(),
                Value::from(format!(
                    "outputs file unreadable, starting without outputs: {why}"
                )),
            )
        }
    };
    let body =
        String::from_utf8(raw.clone()).map_err(|e| failed(&full, &std::io::Error::other(e)))?;
    let given = member(params, "path")?.as_str().unwrap_or_default();
    let folder = dirname(given);
    reply.insert("path".into(), Value::from(basename(&text(&full))));
    reply.insert(
        "dir".into(),
        Value::from(if folder.is_empty() { "." } else { folder }),
    );
    reply.insert("version".into(), Value::from(version_of_bytes(&raw)));
    reply.insert("frontmatter".into(), Value::Object(deck_frontmatter(&body)));
    reply.insert("text".into(), Value::from(body));
    Ok(Value::Object(reply))
}

/// `slides/save {path, text, outputs, version}`: write the deck and its outputs; `{version}`.
///
/// A stale or missing version is a 409 and nothing is written. The outputs sidecar goes first: if
/// the deck write then fails, the user's text is untouched and the next save retries both.
///
/// # Errors
/// The request is malformed (400), the version is stale (409), or the host refused a write.
pub async fn save(params: &Value, ctx: &Ctx) -> Result<Value, Error> {
    let full = deck_path(&ctx.workspace, member(params, "path")?)?;
    let outputs = params.get("outputs").unwrap_or(&json!({})).clone();
    let (Some(body), true) = (params["text"].as_str(), outputs.is_object()) else {
        return Err(Error::refused("expected {text: str, outputs: object}", 400));
    };
    let base = need_version(&params["version"], &full)?;
    let side = sidecars(&full)?.0;
    write(
        ctx,
        &side,
        Written::Text(&dumps(&outputs, None)),
        version_of(&side)?.as_deref(),
    )
    .await?;
    let version = write(ctx, &full, Written::Text(body), base.as_deref()).await?;
    Ok(json!({"version": version}))
}

/// `slides/comments {path}`: `{comments: {itemId: [...]}, version}` of the deck's sidecar.
///
/// # Errors
/// The deck is not in the workspace.
pub fn comments(params: &Value, ctx: &Ctx) -> Result<Value, Error> {
    let side = sidecars(&deck_path(&ctx.workspace, member(params, "path")?)?)?.1;
    let (data, version) = match read_object(&side) {
        Ok(read) => read,
        Err(_) => (Map::new(), version_of(&side)?),
    };
    Ok(json!({"comments": data, "version": version}))
}

/// `slides/save_comments {path, comments, version}`: replace the sidecar; `{version}`.
///
/// A stale version is a 409 like the deck's; "new" stands for a sidecar that does not exist yet.
///
/// # Errors
/// The request is malformed (400), the version is stale (409), or the host refused the write.
pub async fn save_comments(params: &Value, ctx: &Ctx) -> Result<Value, Error> {
    let side = sidecars(&deck_path(&ctx.workspace, member(params, "path")?)?)?.1;
    let comments = &params["comments"];
    if !comments.is_object() {
        return Err(Error::refused("expected {comments: object}", 400));
    }
    let base = need_version(&params["version"], &side)?;
    let version = write(
        ctx,
        &side,
        Written::Text(&dumps(comments, Some(1))),
        base.as_deref(),
    )
    .await?;
    Ok(json!({"version": version}))
}

/// The stem and extension of an upload's name: the stem made of word characters, dots and hyphens
/// only (at most 64 of them, `asset` when nothing is left), the extension in lower case.
fn asset_name(name: &str) -> (String, String) {
    let (stem, ext) = name.rsplit_once('.').unwrap_or(("", name));
    let mut safe = String::new();
    let mut in_run = false;
    for c in stem.chars() {
        if is_word(c) || c == '.' || c == '-' {
            safe.push(c);
            in_run = false;
        } else if !in_run {
            safe.push('-');
            in_run = true;
        }
    }
    let kept: String = safe.trim_matches(['.', '-']).chars().take(64).collect();
    (
        if kept.is_empty() {
            "asset".to_owned()
        } else {
            kept
        },
        ext.to_lowercase(),
    )
}

/// `slides/asset {path, name, bytes}`: store an image or video beside the deck; `{path}`.
///
/// The file lands in the deck's `assets/` folder under a safe name, with a numeric suffix when the
/// name is taken: an existing file is never overwritten. `path` of the answer is deck-relative.
///
/// # Errors
/// The kind is not accepted or `assets` leads out of the deck folder (400), no free name is left
/// (409), or the host refused a write.
pub async fn asset(params: &Value, ctx: &Ctx) -> Result<Value, Error> {
    let deck = deck_path(&ctx.workspace, member(params, "path")?)?;
    let deck_folder = deck.parent().map(Path::to_path_buf).unwrap_or_default();
    let name = params.get("name").map_or(Ok(""), pytext::string)?;
    let (stem, ext) = asset_name(basename(name));
    if !UPLOAD_EXT.contains(&ext.as_str()) {
        let kinds = UPLOAD_EXT.join(", ");
        return Err(Error::refused(
            format!("only {kinds} files can be added"),
            400,
        ));
    }
    let folder = deck_folder.join("assets");
    if !is_inside(&deck_folder, &folder) {
        return Err(Error::refused(
            "assets is a link out of the deck folder",
            400,
        ));
    }
    fs::create_dir_all(&folder).map_err(|e| failed(&folder, &e))?;
    let data = b64decode(pytext::string(member(params, "bytes")?)?)?;
    for attempt in 0..MAX_NAME_TRIES {
        let suffix = if attempt == 0 {
            String::new()
        } else {
            format!("-{attempt}")
        };
        let name = format!("{stem}{suffix}.{ext}");
        match write(ctx, &folder.join(&name), Written::Bytes(&data), None).await {
            Ok(_) => return Ok(json!({"path": format!("assets/{name}")})),
            Err(Error::Refused {
                status: Some(409), ..
            }) => {}
            Err(other) => return Err(other),
        }
    }
    Err(Error::refused("too many files with that name", 409))
}

/// `slides/include {path, file}`: `{text}` of another deck whose slides the page splices in.
///
/// `file` is a .md inside the deck's folder other than the deck, at most 1 MB.
///
/// # Errors
/// The file is not an includable deck (404).
pub fn include(params: &Value, ctx: &Ctx) -> Result<Value, Error> {
    let full = deck_path(&ctx.workspace, member(params, "path")?)?;
    let base = full.parent().map(Path::to_path_buf).unwrap_or_default();
    let rel = pytext::string(member(params, "file")?)?;
    let target: PathBuf = realpath(&base.join(rel));
    let includable = rel.ends_with(".md")
        && !rel.starts_with('/')
        && is_inside(&base, &target)
        && target != full
        && fs::metadata(&target).is_ok_and(|meta| meta.is_file() && meta.len() <= MAX_INCLUDE);
    if !includable {
        return Err(Error::refused(
            format!("{rel}: not an includable deck"),
            404,
        ));
    }
    let body = crate::references::read_text(&target)?;
    Ok(json!({"text": body}))
}
