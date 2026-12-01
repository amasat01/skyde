//! The workspace bundle: one `.skydebundle` file that carries a workspace to another Mac.
//!
//! It is a zip holding a `git bundle` of the workspace's main branch (the whole history), the
//! git-ignored files the deck needs, and `manifest.json`. Opening one makes a NEW workspace.

use std::fs::File;
use std::io::{Read, Seek, Write};
use std::path::Path;
use std::sync::Arc;

use serde_json::{Value, json};
use skyde_core::error::{Error, Result};
use skyde_core::{Config, Host};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::gitrun;
use crate::layout::{Undo, new_folder};
use crate::local::write_atomic;
use crate::scratch::Scratch;
use crate::workspace::{FORMAT, OUTPUTS, Workspace, expand_user};

/// The extension of a bundle file.
pub const EXTENSION: &str = ".skydebundle";
const MANIFEST: &str = "manifest.json";
/// The git bundle inside the zip.
const HISTORY: &str = "history.bundle";
/// Git-ignored files that travel: the cells' last outputs.
const CARRIED: [&str; 1] = [OUTPUTS];
/// The Unix file-type bits of a symbolic link, in a zip entry's mode.
const SYMLINK_MODE: u32 = 0o120_000;

/// Write a `.skydebundle` of `workspace` to the file `path`. A dirty tree is first committed as
/// `Automatic version before export`, so the bundle holds everything on disk; under the
/// workspace lock, so no save changes the tree meanwhile. Git and the zip writer work from file
/// to file, so media of any size never sits in memory.
///
/// # Errors
/// git failed or the zip could not be written.
pub async fn export_bundle(host: &Host, workspace: &Workspace, path: &Path) -> Result<()> {
    let _held = workspace.lock.lock().await;
    workspace
        .commit_if_dirty("Automatic version before export")
        .await?;
    let carried: Vec<&str> = CARRIED
        .iter()
        .copied()
        .filter(|rel| workspace.path(rel).is_file())
        .collect();
    let scratch = Scratch::new(&host.config)?;
    scratch.create()?;
    let history = scratch.0.join(HISTORY);
    let target = history.to_string_lossy().into_owned();
    gitrun::ok(
        &workspace.folder,
        &["bundle", "create", &target, "main"],
        None,
    )
    .await?;
    let manifest = json!({
        "format": FORMAT,
        "id": workspace.id(),
        "open": workspace.open(),
        "created": iso_utc_now(),
        "contents": {"history": HISTORY, "files": carried},
    });
    let (folder, path) = (workspace.folder.clone(), path.to_owned());
    let carried: Vec<String> = carried.into_iter().map(str::to_owned).collect();
    tokio::task::spawn_blocking(move || write_zip(&path, &history, &folder, &carried, &manifest))
        .await
        .map_err(|e| Error::refused(e.to_string()))??;
    Ok(())
}

/// The time as an ISO 8601 UTC text without sub-seconds, e.g. `2026-11-25T10:00:00+00:00`.
fn iso_utc_now() -> String {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0));
    let (year, month, day, hour, minute, second) = crate::versions::utc_fields(seconds);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}+00:00")
}

fn write_zip(
    path: &Path,
    history: &Path,
    folder: &Path,
    carried: &[String],
    manifest: &Value,
) -> Result<()> {
    let bad = |e: zip::result::ZipError| Error::refused(format!("cannot write the bundle: {e}"));
    let mut zip = ZipWriter::new(File::create(path)?);
    // a git bundle is already packed: stored, never compressed
    let stored = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Stored)
        .large_file(true);
    zip.start_file(HISTORY, stored).map_err(bad)?;
    std::io::copy(&mut File::open(history)?, &mut zip)?;
    for rel in carried {
        zip.start_file(format!("files/{rel}"), stored)
            .map_err(bad)?;
        std::io::copy(&mut File::open(folder.join(rel))?, &mut zip)?;
    }
    zip.start_file(MANIFEST, stored).map_err(bad)?;
    zip.write_all(serde_json::to_string_pretty(manifest)?.as_bytes())?;
    zip.finish().map_err(bad)?;
    Ok(())
}

/// True when the zip entry or file path `name` is absolute or climbs out of its folder. Zip names
/// are checked as text here; [`read_bundle`] refuses link members, so every entry is a regular
/// file.
fn leaves_folder(name: &str) -> bool {
    let mut depth = 0i32;
    for part in name.split('/').filter(|p| !p.is_empty() && *p != ".") {
        depth += if part == ".." { -1 } else { 1 };
        if depth < 0 {
            return true;
        }
    }
    name.starts_with('/') || name.contains('\\')
}

/// A name as Python's `repr` shows it, for messages.
fn shown(value: &Value) -> String {
    value
        .as_str()
        .map_or_else(|| value.to_string(), crate::kernel_setup::py_repr)
}

/// The manifest of the open zip, after checking what a safe bundle needs. It refuses, by name,
/// a zip without a manifest, a manifest of another format or that does not list what it holds,
/// an entry or listed file whose path leaves the folder it is unpacked into, and a member that
/// is a symbolic link.
fn read_bundle<R: Read + Seek>(zip: &mut ZipArchive<R>) -> Result<Value> {
    let names: Vec<String> = zip.file_names().map(str::to_owned).collect();
    for index in 0..zip.len() {
        let entry = zip
            .by_index(index)
            .map_err(|e| Error::refused(e.to_string()))?;
        if leaves_folder(entry.name()) {
            return Err(Error::refused(format!(
                "the bundle has an entry that leaves its folder: {}",
                entry.name()
            )));
        }
        if entry
            .unix_mode()
            .is_some_and(|mode| mode & 0o170_000 == SYMLINK_MODE)
        {
            return Err(Error::refused(format!(
                "the bundle has a link, which a bundle never holds: {}",
                entry.name()
            )));
        }
    }
    let unreadable = |cause: String| {
        Error::refused(format!(
            "not a workspace bundle: no readable {MANIFEST} ({cause})"
        ))
    };
    let mut text = String::new();
    zip.by_name(MANIFEST)
        .map_err(|e| unreadable(e.to_string()))?
        .read_to_string(&mut text)
        .map_err(|e| unreadable(e.to_string()))?;
    let manifest: Value = serde_json::from_str(&text).map_err(|e| unreadable(e.to_string()))?;
    if manifest.get("format") != Some(&json!(FORMAT)) {
        let found = manifest.get("format").unwrap_or(&manifest);
        return Err(Error::refused(format!(
            "unknown bundle format {}: this app reads format {FORMAT}",
            shown(found)
        )));
    }
    let contents = &manifest["contents"];
    let listed = contents["files"].as_array();
    let history = contents["history"].as_str();
    if !contents.is_object()
        || listed.is_none()
        || history.is_none_or(|h| !names.iter().any(|n| n == h))
    {
        return Err(Error::refused(
            "the bundle's manifest does not list its history and files",
        ));
    }
    for rel in listed.into_iter().flatten() {
        let holdable = rel
            .as_str()
            .is_some_and(|r| !leaves_folder(r) && names.contains(&format!("files/{r}")));
        if !holdable {
            return Err(Error::refused(format!(
                "the bundle lists a file it cannot hold: {}",
                shown(rel)
            )));
        }
    }
    Ok(manifest)
}

/// Make a NEW workspace in `folder` (new or empty) from the bundle file `path`. The history is
/// cloned from the git bundle, no remote is kept, and the workspace gets a new id (so it never
/// shares a mirror) and no target of its own yet; that is committed as one more version. The
/// carried git-ignored files are put back. Template trust is not carried: a received template
/// asks like any other. A step that fails removes the folder this call made.
///
/// # Errors
/// The bundle is not a safe workspace bundle, the folder is busy, or git failed.
pub async fn open_bundle(config: &Config, path: &str, folder: &str) -> Result<Arc<Workspace>> {
    let path = expand_user(path);
    let not_a_bundle = |cause: String| {
        Error::refused(format!(
            "{} is not a workspace bundle: {cause}",
            path.display()
        ))
    };
    let mut zip = ZipArchive::new(File::open(&path).map_err(|e| not_a_bundle(e.to_string()))?)
        .map_err(|e| not_a_bundle(e.to_string()))?;
    let manifest = read_bundle(&mut zip)?;
    let folder = new_folder(folder)?;
    if let Some(parent) = folder.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let undo = Undo::new(&folder);
    let scratch = Scratch::new(config)?;
    scratch.create()?;
    let history = scratch.0.join(HISTORY);
    let history_name = manifest["contents"]["history"].as_str().unwrap_or(HISTORY);
    std::io::copy(
        &mut zip
            .by_name(history_name)
            .map_err(|e| Error::refused(e.to_string()))?,
        &mut File::create(&history)?,
    )?;
    let (source, target) = (
        history.to_string_lossy().into_owned(),
        folder.to_string_lossy().into_owned(),
    );
    let parent = folder.parent().unwrap_or_else(|| Path::new("/"));
    gitrun::ok(
        parent,
        &["clone", "--branch", "main", &source, &target],
        None,
    )
    .await?;
    gitrun::ok(&folder, &["remote", "remove", "origin"], None).await?;
    for rel in manifest["contents"]["files"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        let mut bytes = Vec::new();
        zip.by_name(&format!("files/{rel}"))
            .map_err(|e| Error::refused(e.to_string()))?
            .read_to_end(&mut bytes)?;
        let destination = folder.join(rel);
        if let Some(parent) = destination.parent() {
            std::fs::create_dir_all(parent)?;
        }
        write_atomic(&destination, &bytes)?;
    }
    let workspace = Workspace::load(&target)?;
    workspace.change_manifest(|m| {
        m["id"] = json!(crate::layout::new_id());
        m["target"] = json!({"host": "local", "path": null});
    })?;
    workspace
        .save_version("Open the bundle as a new workspace")
        .await?;
    undo.done();
    Ok(Arc::new(workspace))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap is the test's failure")]

    use super::*;
    use crate::layout::create_workspace;
    use crate::testing::host;

    #[tokio::test]
    async fn a_bundle_opens_as_a_new_workspace_with_the_history_and_the_outputs_and_its_own_id() {
        let dir = tempfile::tempdir().unwrap();
        let host = host(&dir.path().join("state"));
        let original = create_workspace(dir.path().join("talk").to_str().unwrap())
            .await
            .unwrap();
        std::fs::write(original.path(OUTPUTS), "{\"a\": []}").unwrap();
        std::fs::write(original.path("talk.md"), "# changed\n").unwrap();
        let file = dir.path().join("talk.skydebundle");
        export_bundle(&host, &original, &file).await.unwrap();
        let copy = open_bundle(
            &host.config,
            file.to_str().unwrap(),
            dir.path().join("copy").to_str().unwrap(),
        )
        .await
        .unwrap();
        assert_ne!(copy.id(), original.id());
        assert_eq!(
            std::fs::read_to_string(copy.path(OUTPUTS)).unwrap(),
            "{\"a\": []}"
        );
        let names: Vec<_> = copy
            .versions()
            .await
            .unwrap()
            .iter()
            .map(|v| v["name"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(
            names,
            [
                "Open the bundle as a new workspace",
                "Automatic version before export",
                "Create the workspace"
            ]
        );
        assert_eq!(copy.target_folder("local"), None);
    }

    #[tokio::test]
    async fn a_file_that_is_not_a_bundle_is_refused_by_name() {
        let dir = tempfile::tempdir().unwrap();
        let host = host(dir.path());
        let plain = dir.path().join("x.skydebundle");
        std::fs::write(&plain, "not a zip").unwrap();
        let error = open_bundle(
            &host.config,
            plain.to_str().unwrap(),
            dir.path().join("w").to_str().unwrap(),
        )
        .await
        .err()
        .unwrap()
        .to_string();
        assert!(error.contains("is not a workspace bundle"), "{error}");
        assert!(!dir.path().join("w").exists());
    }

    #[test]
    fn a_path_that_climbs_out_or_is_absolute_leaves_its_folder() {
        for bad in ["/etc/x", "../x", "a/../../x", "a\\b", ".."] {
            assert!(leaves_folder(bad), "{bad}");
        }
        for good in ["files/.skyde/outputs.json", "a/../b", "./a"] {
            assert!(!leaves_folder(good), "{good}");
        }
    }

    #[test]
    fn the_export_time_is_an_iso_utc_text() {
        let now = iso_utc_now();
        assert_eq!(now.len(), 25);
        assert!(now.ends_with("+00:00") && &now[10..11] == "T");
    }
}
