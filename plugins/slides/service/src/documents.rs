//! What the host asks of a deck: its cells, the files it references, its sidecars, its front matter.
//!
//! Every path is relative to the workspace folder the host gave at the handshake.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use skyde_service::Error;

use crate::Ctx;
use crate::deckfile::{Block, deck_frontmatter, fenced_blocks};
use crate::paths::{is_inside, realpath, text};
use crate::pytext::{self, is_space, member};
use crate::references::{point_template_at, read_text, referenced_files, snapshots_oldest_first};

/// The host's workspace folder: its manifest and the sidecars of its deck.
const SKYDE_FOLDER: &str = ".skyde";

/// The real path of deck `path` of the workspace.
///
/// # Errors
/// `path` is missing (400), or is not a file inside the workspace (404).
pub fn deck_path(workspace: &str, path: &Value) -> Result<PathBuf, Error> {
    let Some(path) = path.as_str().filter(|path| !path.is_empty()) else {
        return Err(Error::refused("a deck path is required", 400));
    };
    let full = realpath(&Path::new(workspace).join(path));
    if !is_inside(Path::new(workspace), &full) || !full.is_file() {
        return Err(Error::refused(
            format!("{path}: no such document in the workspace"),
            404,
        ));
    }
    Ok(full)
}

/// The `(outputs, comments)` sidecar paths of the deck file `deck`.
///
/// A deck that a workspace opens (its folder holds `.skyde/workspace.json` listing it in `open`, or
/// naming it as `deck` in an older manifest) keeps them in `.skyde/`; any other deck keeps them
/// beside itself. This is the one rule.
///
/// # Errors
/// The manifest's `open` is neither a list, a text nor an object.
pub fn sidecars(deck: &Path) -> Result<(PathBuf, PathBuf), Error> {
    let folder = deck.parent().unwrap_or(Path::new(""));
    let name = deck
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let manifest = std::fs::read(folder.join(SKYDE_FOLDER).join("workspace.json"))
        .ok()
        .and_then(|raw| serde_json::from_slice::<Value>(&raw).ok());
    if let Some(manifest) = manifest.filter(Value::is_object)
        && opens(&manifest, &name)?
    {
        let kept = folder.join(SKYDE_FOLDER);
        return Ok((kept.join("outputs.json"), kept.join("comments.json")));
    }
    Ok((
        format!("{}.outputs.json", deck.display()).into(),
        format!("{}.comments.json", deck.display()).into(),
    ))
}

/// True when the workspace `manifest` lists `name` in `open`, or names it as `deck` when it has no
/// `open`.
fn opens(manifest: &Value, name: &str) -> Result<bool, Error> {
    Ok(match manifest.get("open") {
        None => manifest.get("deck").and_then(Value::as_str) == Some(name),
        Some(Value::Array(listed)) => listed.iter().any(|item| item.as_str() == Some(name)),
        Some(Value::String(listed)) => listed.contains(name),
        Some(Value::Object(listed)) => listed.contains_key(name),
        Some(other) => {
            return Err(Error::Internal(format!(
                "TypeError: argument of type {} is not iterable",
                pytext::repr(other)
            )));
        }
    })
}

/// The runnable code cells of a deck in order, as `{id, lang, code, timeout}`.
///
/// Ids are the ones the page uses: an explicit `:id:`, else c1, c2, ...
///
/// # Errors
/// A `:timeout:` is not a number.
pub fn cell_list(blocks: &[Block]) -> Result<Vec<Value>, Error> {
    let mut cells: Vec<(Option<String>, Value)> = Vec::new();
    for block in blocks {
        let Some(lang) = block
            .info
            .strip_prefix("{code-cell}")
            .map(|rest| rest.trim_start_matches(is_space))
        else {
            continue;
        };
        if lang.chars().any(is_space) {
            continue;
        }
        let timeout = match block
            .option("timeout")
            .filter(|timeout| !timeout.is_empty())
        {
            Some(timeout) => json!(timeout.parse::<f64>().map_err(|_| {
                Error::Internal(format!(
                    "ValueError({})",
                    pytext::quoted(&format!(
                        "could not convert string to float: {}",
                        pytext::quoted(timeout)
                    ))
                ))
            })?),
            None => Value::Null,
        };
        let id = block.option("id").map(str::to_owned);
        let lang = if lang.is_empty() { "python" } else { lang };
        cells.push((
            id,
            json!({"id": null, "lang": lang, "code": block.code, "timeout": timeout}),
        ));
    }
    // explicit ids are kept (an empty one counts as none); the others get the first free `c<n>`
    let used: Vec<String> = cells
        .iter()
        .filter_map(|(id, _)| id.clone().filter(|id| !id.is_empty()))
        .collect();
    let mut counter = 0;
    Ok(cells
        .into_iter()
        .map(|(id, mut cell)| {
            let id = id.filter(|id| !id.is_empty()).unwrap_or_else(|| {
                loop {
                    counter += 1;
                    let candidate = format!("c{counter}");
                    if !used.contains(&candidate) {
                        break candidate;
                    }
                }
            });
            cell["id"] = Value::from(id);
            cell
        })
        .collect())
}

/// The `{web}` items among a deck's blocks that name a host port: `{port, base, id}`.
#[must_use]
pub fn web_items(blocks: &[Block]) -> Vec<Value> {
    blocks
        .iter()
        .filter(|block| block.info.starts_with("{web}"))
        .filter_map(|block| {
            let port = block
                .option("port")
                .filter(|p| p.bytes().all(|b| b.is_ascii_digit()))?;
            let port = port
                .parse::<u32>()
                .ok()
                .filter(|p| (1..65536).contains(p))?;
            Some(json!({
                "port": port,
                "base": matches!(block.option("base"), Some("true" | "")),
                "id": block.option("id"),
            }))
        })
        .collect()
}

/// `slides/cells {path}`: `{cells, web, outputs}`: what runs, what proxies, where outputs go.
///
/// # Errors
/// The deck is not in the workspace, or cannot be read.
pub fn cells(params: &Value, ctx: &Ctx) -> Result<Value, Error> {
    let deck = deck_path(&ctx.workspace, &params["path"])?;
    let blocks = fenced_blocks(&read_text(&deck)?);
    Ok(json!({
        "cells": cell_list(&blocks)?,
        "web": web_items(&blocks),
        "outputs": text(&sidecars(&deck)?.0),
    }))
}

/// `slides/files {path}`: what a workspace made from the deck copies.
///
/// `files` and `trees` are `[[path in the workspace, source]]` (the host walks each tree), `text`
/// is the deck as the workspace's copy must read, `history` the old snapshots `[[name, text]]`
/// oldest first, `sidecars` the outputs and comments files of the deck.
///
/// # Errors
/// The deck is not in the workspace, or a file it references cannot be read.
pub fn files(params: &Value, ctx: &Ctx) -> Result<Value, Error> {
    let deck = deck_path(&ctx.workspace, &params["path"])?;
    let copy = referenced_files(&deck)?;
    let mut body = read_text(&deck)?;
    if let Some(template) = &copy.template {
        body = point_template_at(&body, template)?;
    }
    let (outputs, comments) = sidecars(&deck)?;
    let pairs = |list: &[(String, String)]| -> Vec<Value> {
        list.iter()
            .map(|(rel, source)| json!([rel, source]))
            .collect()
    };
    let history: Vec<Value> = snapshots_oldest_first(&deck)?
        .into_iter()
        .map(|(name, snapshot)| json!([name, snapshot]))
        .collect();
    Ok(json!({
        "files": pairs(&copy.files),
        "trees": pairs(&copy.trees),
        "text": body,
        "history": history,
        "sidecars": {"outputs": text(&outputs), "comments": text(&comments)},
    }))
}

/// `slides/frontmatter {text}`: the flat `key: value` pairs of a deck's front matter.
///
/// # Errors
/// `text` is missing or not a string.
pub fn frontmatter(params: &Value) -> Result<Value, Error> {
    Ok(Value::Object(deck_frontmatter(pytext::string(member(
        params, "text",
    )?)?)))
}
