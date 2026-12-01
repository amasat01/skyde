//! Exports that turn the page's frozen deck into a file: a notebook, two zips and a .pptx.
//!
//! The page posts what it currently displays (slide text, each shown cell's code and output
//! events, rendered slide pictures); this module only converts it, so the files hold the cells
//! exactly as they stand on the page. The .pptx is built by `pptx_export` from the same kind of
//! post; PDF and HTML are made by the page.

use std::io::{Cursor, Write};
use std::path::Path;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};
use skyde_service::Error;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use crate::Ctx;
use crate::pptx_export;
use crate::pytext::{self, b64decode, dumps, is_word, member, strip};

const NOTEBOOK_MIME: &str = "application/x-ipynb+json";
const PPTX_MIME: &str = "application/vnd.openxmlformats-officedocument.presentationml.presentation";
const ZIP_MIME: &str = "application/zip";

/// The export kinds the page may ask for, sorted.
const KINDS: [&str; 4] = ["images", "ipynb", "markdown", "pptx"];

/// A failure of a builder on what the post holds: the post is refused with the failure named.
fn bad(kind: &str, detail: impl std::fmt::Display) -> Error {
    Error::refused(format!("{kind}: {detail}"), 400)
}

/// The member `key` of `object`, or the refusal a missing one is.
fn need<'a>(object: &'a Value, key: &str) -> Result<&'a Value, Error> {
    object
        .get(key)
        .ok_or_else(|| bad("KeyError", pytext::repr(&Value::from(key))))
}

/// The member `key` of `object` as text.
fn text_of<'a>(object: &'a Value, key: &str) -> Result<&'a str, Error> {
    need(object, key)?
        .as_str()
        .ok_or_else(|| bad("TypeError", format!("{key} is not a string")))
}

/// The member `key` of `object` as a list.
fn list_of<'a>(object: &'a Value, key: &str) -> Result<&'a Vec<Value>, Error> {
    need(object, key)?
        .as_array()
        .ok_or_else(|| bad("TypeError", format!("{key} is not a list")))
}

/// A member that is null or empty counts as absent.
fn present(value: &Value) -> Option<&Value> {
    match value {
        Value::Null => None,
        Value::String(text) if text.is_empty() => None,
        Value::Array(items) if items.is_empty() => None,
        other => Some(other),
    }
}

/// The bytes behind a `data:...;base64,` URL.
fn data_url_bytes(url: &str) -> Result<Vec<u8>, Error> {
    let (_, payload) = url
        .split_once(',')
        .ok_or_else(|| bad("IndexError", "list index out of range"))?;
    b64decode(payload).map_err(|e| bad("Error", e))
}

/// One nbformat output of a cell event of the page, or none for an event with no output.
fn notebook_output(event: &Value) -> Option<Value> {
    let empty = json!({});
    let content = present(&event["content"]).unwrap_or(&empty);
    let or = |key: &str, default: Value| content.get(key).cloned().unwrap_or(default);
    match event["type"].as_str()? {
        "stream" => Some(json!({
            "output_type": "stream",
            "name": present(&content["name"]).cloned().unwrap_or_else(|| json!("stdout")),
            "text": or("text", json!("")),
        })),
        kind @ ("display_data" | "execute_result") => {
            let mut out = json!({
                "output_type": kind,
                "data": or("data", json!({})),
                "metadata": or("metadata", json!({})),
            });
            if kind == "execute_result" {
                out["execution_count"] = Value::Null;
            }
            Some(out)
        }
        "error" => {
            let (name, value) = (or("ename", json!("")), or("evalue", json!("")));
            let traceback = present(&content["traceback"]).cloned().unwrap_or_else(|| {
                json!([format!(
                    "{}: {}",
                    pytext::str_of(&name),
                    pytext::str_of(&value)
                )])
            });
            Some(json!({
                "output_type": "error", "ename": name, "evalue": value, "traceback": traceback,
            }))
        }
        _ => None,
    }
}

/// A nbformat 4.5 notebook: per slide a markdown cell, then its shown cells with outputs.
///
/// A cell the slide hides arrives with `code` null and is written with an empty source, so its
/// outputs are kept only where the page displays them.
fn build_notebook(spec: &Value) -> Result<Vec<u8>, Error> {
    let mut cells: Vec<Value> = Vec::new();
    for (n, slide) in list_of(spec, "slides")?.iter().enumerate() {
        let n = n + 1;
        let body = text_of(slide, "text")?;
        if !strip(body).is_empty() {
            cells.push(json!({
                "cell_type": "markdown", "id": format!("slide-{n}"), "metadata": {}, "source": body,
            }));
        }
        for (k, cell) in list_of(slide, "cells")?.iter().enumerate() {
            let outputs: Vec<Value> = list_of(cell, "events")?
                .iter()
                .filter_map(notebook_output)
                .collect();
            cells.push(json!({
                "cell_type": "code",
                "id": format!("slide-{n}-cell-{}", k + 1),
                "metadata": {},
                "execution_count": null,
                "source": present(need(cell, "code")?).cloned().unwrap_or_else(|| json!("")),
                "outputs": outputs,
            }));
        }
    }
    let notebook = json!({
        "nbformat": 4,
        "nbformat_minor": 5,
        "metadata": {
            "kernelspec": {"name": "python3", "display_name": "Python 3", "language": "python"},
            "language_info": {"name": "python"},
        },
        "cells": cells,
    });
    Ok(dumps(&notebook, Some(1)).into_bytes())
}

/// `text` as a markdown code fence of `language`.
fn fenced(language: &str, text: &str) -> String {
    format!("```{language}\n{}\n```", text.trim_end_matches('\n'))
}

/// Markdown blocks for a cell's events; image outputs are added to `images` under `stem`.
fn markdown_for_outputs(
    events: &[Value],
    stem: &str,
    images: &mut Vec<(String, Vec<u8>)>,
) -> Result<Vec<String>, Error> {
    let mut blocks = Vec::new();
    for event in events {
        let Some(out) = notebook_output(event) else {
            continue;
        };
        let data = present(&out["data"]).cloned().unwrap_or_else(|| json!({}));
        let as_text = |value: &Value| {
            value.as_str().map(str::to_owned).ok_or_else(|| {
                bad(
                    "AttributeError",
                    format!("{} has no attribute 'rstrip'", pytext::repr(value)),
                )
            })
        };
        let text = match out["output_type"].as_str() {
            Some("stream") => as_text(&out["text"])?,
            Some("error") => {
                let lines = out["traceback"]
                    .as_array()
                    .map_or_else(Vec::new, Clone::clone);
                lines
                    .iter()
                    .map(pytext::str_of)
                    .collect::<Vec<_>>()
                    .join("\n")
            }
            _ if data.get("image/png").is_some() => {
                let name = format!("images/{stem}-{}.png", images.len() + 1);
                images.push((
                    name.clone(),
                    b64decode(pytext::string(&data["image/png"])?)?,
                ));
                blocks.push(format!("![output]({name})"));
                continue;
            }
            _ if data.get("text/plain").is_some() => as_text(&data["text/plain"])?,
            _ => {
                blocks.push(
                    data.get("text/html")
                        .map_or_else(String::new, pytext::str_of),
                );
                continue;
            }
        };
        blocks.push(fenced("text", &text));
    }
    Ok(blocks)
}

/// A zip in memory: each `(name, bytes)` stored under its name with `method`.
fn zip_of(files: &[(String, Vec<u8>)], method: CompressionMethod) -> Result<Vec<u8>, Error> {
    let broken = |e: &dyn std::fmt::Display| bad("BadZipFile", e);
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(method);
    for (name, data) in files {
        zip.start_file(name.as_str(), options)
            .map_err(|e| broken(&e))?;
        zip.write_all(data).map_err(|e| broken(&e))?;
    }
    Ok(zip.finish().map_err(|e| broken(&e))?.into_inner())
}

/// `<name>.md` (slides split by `---`, cells fenced, outputs after them) and `images/`.
fn build_markdown_zip(spec: &Value) -> Result<Vec<u8>, Error> {
    let mut images: Vec<(String, Vec<u8>)> = Vec::new();
    let mut slides: Vec<String> = Vec::new();
    for (n, slide) in list_of(spec, "slides")?.iter().enumerate() {
        let n = n + 1;
        let mut parts = vec![strip(text_of(slide, "text")?).to_owned()];
        for (k, cell) in list_of(slide, "cells")?.iter().enumerate() {
            if let Some(code) = need(cell, "code")?.as_str() {
                parts.push(fenced("python", code));
            }
            let events = list_of(cell, "events")?;
            parts.extend(markdown_for_outputs(
                events,
                &format!("slide-{n}-cell-{}", k + 1),
                &mut images,
            )?);
        }
        if let Some(notes) = present(need(slide, "notes")?) {
            parts.push(format!("<!--\n{}\n-->", pytext::str_of(notes)));
        }
        slides.push(
            parts
                .into_iter()
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join("\n\n"),
        );
    }
    let mut files = vec![(
        format!("{}.md", text_of(spec, "name")?),
        format!("{}\n", slides.join("\n\n---\n\n")).into_bytes(),
    )];
    files.extend(images);
    zip_of(&files, CompressionMethod::Deflated)
}

/// One PNG per slide, at the size the page drew it: `slide-001.png`, `slide-002.png`, ...
fn build_images_zip(spec: &Value) -> Result<Vec<u8>, Error> {
    let mut files = Vec::new();
    for (n, slide) in list_of(spec, "slides")?.iter().enumerate() {
        files.push((
            format!("slide-{:03}.png", n + 1),
            data_url_bytes(text_of(slide, "png")?)?,
        ));
    }
    zip_of(&files, CompressionMethod::Stored)
}

/// The file name of an export: what is not a word character, a dot, a hyphen or a space becomes `_`.
fn safe_name(name: &str) -> String {
    name.chars()
        .map(|c| {
            if is_word(c) || matches!(c, '.' | '-' | ' ') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// `slides/export {kind, spec, outputs?, dir?}`: the frozen deck in, the file out.
///
/// `dir` is the deck's folder relative to the workspace (a template .pptx is read from it).
/// The answer is `{bytes, type}`, which the generic route serves as the file. A builder fails
/// on whatever the posted spec holds, and the failure is a 400 naming its type.
///
/// # Errors
/// The kind is unknown (404), or the builder failed on the spec (400).
pub fn export(params: &Value, ctx: &Ctx) -> Result<Value, Error> {
    let kind = &params["kind"];
    let Some(kind) = kind.as_str().filter(|kind| KINDS.contains(kind)) else {
        let known = KINDS
            .iter()
            .map(|k| format!("'{k}'"))
            .collect::<Vec<_>>()
            .join(", ");
        return Err(Error::refused(
            format!(
                "unknown export {}; use one of [{known}]",
                pytext::str_of(kind)
            ),
            404,
        ));
    };
    let mut spec = member(params, "spec")?.clone();
    if let Some(name) = spec.get("name") {
        let name = name
            .as_str()
            .ok_or_else(|| bad("TypeError", "name is not a string"))?;
        let safe = safe_name(name);
        spec["name"] = Value::from(if safe.is_empty() { "slides" } else { &safe });
    }
    let dir = present(&params["dir"])
        .and_then(Value::as_str)
        .unwrap_or(".");
    let deck_dir = Path::new(&ctx.workspace).join(dir);
    let (data, mime) = match kind {
        "ipynb" => (build_notebook(&spec)?, NOTEBOOK_MIME),
        "markdown" => (build_markdown_zip(&spec)?, ZIP_MIME),
        "images" => (build_images_zip(&spec)?, ZIP_MIME),
        _ => {
            let outputs = params.get("outputs").unwrap_or(&Value::Null);
            let built = pptx_export::build(&spec, &deck_dir, outputs);
            (
                built.map_err(|e| Error::refused(e.to_string(), 400))?,
                PPTX_MIME,
            )
        }
    };
    Ok(json!({"bytes": STANDARD.encode(data), "type": mime}))
}
