//! The decks of the workspace folder.

use std::fs;
use std::path::Path;

use serde_json::{Value, json};
use skyde_service::Error;

use crate::Ctx;
use crate::paths::is_inside;

/// The names in the folder `path`, sorted.
fn names(path: &Path) -> Result<Vec<String>, Error> {
    let failed = |e: std::io::Error| Error::Internal(format!("{}: {e}", path.display()));
    let mut names: Vec<String> = fs::read_dir(path)
        .map_err(failed)?
        .map(|entry| entry.map(|entry| entry.file_name().to_string_lossy().into_owned()))
        .collect::<Result<_, _>>()
        .map_err(failed)?;
    names.sort();
    Ok(names)
}

/// The `.md` decks in `root` and one folder level below (relative paths).
///
/// Hidden entries and asset folders are skipped, and so are the `<deck>.snapshots` folders that
/// older versions of the app left beside a deck (their files are old versions, not decks).
///
/// # Errors
/// A folder cannot be listed.
pub fn list_decks(root: &Path) -> Result<Vec<String>, Error> {
    let mut out = Vec::new();
    for name in names(root)? {
        let path = root.join(&name);
        if name.starts_with('.')
            || name.ends_with(".snapshots")
            || name.ends_with(".outputs.json")
            || !is_inside(root, &path)
        {
            continue;
        }
        if name.ends_with(".md") && path.is_file() {
            out.push(name);
        } else if path.is_dir() && name != "assets" {
            out.extend(
                names(&path)?
                    .into_iter()
                    .filter(|deck| {
                        deck.ends_with(".md") && !deck.starts_with('.') && path.join(deck).is_file()
                    })
                    .map(|deck| format!("{name}/{deck}")),
            );
        }
    }
    Ok(out)
}

/// `slides/decks {}`: `{decks}`, the `.md` decks of the workspace folder (see `list_decks`).
/// The host gives "" while nothing is open (an app started without a deck or folder): then there
/// is nothing to list, `{decks: []}`, not an error.
///
/// # Errors
/// The workspace folder cannot be listed.
pub fn decks(ctx: &Ctx) -> Result<Value, Error> {
    if ctx.workspace.is_empty() {
        return Ok(json!({"decks": []}));
    }
    Ok(json!({"decks": list_decks(Path::new(&ctx.workspace))?}))
}
