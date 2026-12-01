//! Previous versions of workspace files: before a save replaces a file's content, the old content
//! is copied to `<folder>/.versions/<file name>/<UTC time>-<hash>.<extension>`, and the newest
//! [`KEEP`] copies of a file stay. A bad save, an empty one included, can always be undone from
//! the copy. Only `local::replace` (the one write path of a user's file) makes copies.

use std::fs;
use std::io::{Error, ErrorKind, Result};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};
use skyde_core::protocol::events::VersionEntry;

use crate::local::write_atomic;

/// The folder, next to the files it holds versions of.
const FOLDER: &str = ".versions";
/// How many versions of one file stay; the oldest go first.
pub const KEEP: usize = 20;
/// Characters of a version's first line shown as its preview.
const PREVIEW_CHARS: usize = 120;
/// Hex characters of the content hash in a version's name.
const HASH_CHARS: usize = 8;

/// The calendar fields (year, month, day, hour, minute, second) of `seconds` since the Unix epoch,
/// in UTC.
pub fn utc_fields(seconds: i64) -> (i64, i64, i64, i64, i64, i64) {
    let (days, rest) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    // civil-from-days (Howard Hinnant's algorithm)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day, rest / 3600, rest % 3600 / 60, rest % 60)
}

/// True for the files that never get versions: anything inside a versions folder (a version of a
/// version), and the outputs sidecar, which the runs of a deck regenerate.
fn exempt(path: &Path) -> bool {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
    let name = name.as_deref().unwrap_or_default();
    let in_versions = path.components().any(|c| c.as_os_str() == FOLDER);
    let sidecar = name.ends_with(".outputs.json")
        || (name == "outputs.json"
            && path.parent().and_then(Path::file_name) == Some(".skyde".as_ref()));
    in_versions || sidecar
}

/// The folder that holds the versions of the file `path`.
fn folder_of(path: &Path) -> Option<std::path::PathBuf> {
    let name = path.file_name()?;
    Some(path.parent()?.join(FOLDER).join(name))
}

/// The version's name: the time (UTC, to the millisecond), the first characters of the content's
/// hash and the file's extension, so equal times still sort apart and the editor knows the kind.
fn version_name(path: &Path, old: &[u8]) -> String {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(0));
    let (year, month, day, hour, minute, second) = utc_fields(millis.div_euclid(1000));
    let hash = format!("{:x}", Sha256::digest(old));
    let extension = path
        .extension()
        .map_or(String::new(), |e| format!(".{}", e.to_string_lossy()));
    format!(
        "{year:04}{month:02}{day:02}T{hour:02}{minute:02}{second:02}.{:03}Z-{}{extension}",
        millis.rem_euclid(1000),
        &hash[..HASH_CHARS]
    )
}

/// Copy the content `path` has now to its versions folder, unless `new` is what it already holds,
/// the file is missing or empty (nothing to lose), or the file is exempt; then drop the versions
/// beyond [`KEEP`].
///
/// # Errors
/// The copy or the pruning failed; the caller still writes the file and says why.
pub fn keep(path: &Path, new: &[u8]) -> Result<()> {
    if exempt(path) {
        return Ok(());
    }
    let old = match fs::read(path) {
        Ok(old) => old,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    if old.is_empty() || old == new {
        return Ok(());
    }
    let folder = folder_of(path).ok_or_else(|| Error::other("the file has no name"))?;
    fs::create_dir_all(&folder)?;
    write_atomic(&folder.join(version_name(path, &old)), &old)?;
    let mut names = names_in(&folder)?;
    names.sort();
    let surplus = names.len().saturating_sub(KEEP);
    for name in &names[..surplus] {
        fs::remove_file(folder.join(name))?;
    }
    Ok(())
}

/// Lines of the save journal that stay.
const JOURNAL_LINES: usize = 1000;
/// The journal's name inside the versions folder of a directory.
const JOURNAL: &str = "journal.log";

/// Enter one line for the write of `path` in the journal of its directory,
/// `<dir>/.versions/journal.log`: UTC time, file name, size before (`-`: no file), size after,
/// who asked (`caller`: the op, or the service whose request it was) and the host's process id.
/// The newest [`JOURNAL_LINES`] lines stay. A write of a file inside a versions folder is not
/// entered, so the journal never records itself.
///
/// # Errors
/// The journal could not be read or written; the caller still writes the file and says why.
pub fn journal(path: &Path, before: Option<u64>, after: usize, caller: &str) -> Result<()> {
    if path.components().any(|c| c.as_os_str() == FOLDER) {
        return Ok(());
    }
    let (Some(name), Some(parent)) = (path.file_name(), path.parent()) else {
        return Err(Error::other("the file has no name"));
    };
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(0));
    let (year, month, day, hour, minute, second) = utc_fields(millis.div_euclid(1000));
    let before = before.map_or("-".to_owned(), |n| n.to_string());
    let line = format!(
        "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{:03}Z\t{}\t{before}\t{after}\t{caller}\tpid={}",
        millis.rem_euclid(1000),
        name.to_string_lossy(),
        std::process::id()
    );
    let folder = parent.join(FOLDER);
    fs::create_dir_all(&folder)?;
    let file = folder.join(JOURNAL);
    let old = match fs::read_to_string(&file) {
        Ok(old) => old,
        Err(error) if error.kind() == ErrorKind::NotFound => String::new(),
        Err(error) => return Err(error),
    };
    let mut lines: Vec<&str> = old.lines().collect();
    lines.push(&line);
    let from = lines.len().saturating_sub(JOURNAL_LINES);
    write_atomic(&file, format!("{}\n", lines[from..].join("\n")).as_bytes())
}

/// The names of the versions in `folder`, in no order.
fn names_in(folder: &Path) -> Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in fs::read_dir(folder)? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        // a half-written copy (temporary name) and the journal are not versions
        if !name.starts_with('.') && name != JOURNAL {
            names.push(name);
        }
    }
    Ok(names)
}

/// The text of a version's first line, cut to [`PREVIEW_CHARS`].
fn preview(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let first = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    first.chars().take(PREVIEW_CHARS).collect()
}

/// The ISO 8601 UTC time a version's name starts with, e.g. `2026-12-01T10:15:00.123Z`.
fn time_of(name: &str) -> String {
    let stamp = name.split('-').next().unwrap_or_default();
    match (
        stamp.get(0..4),
        stamp.get(4..6),
        stamp.get(6..8),
        stamp.get(9..11),
    ) {
        (Some(y), Some(mo), Some(d), Some(h)) => format!(
            "{y}-{mo}-{d}T{h}:{}:{}.{}Z",
            stamp.get(11..13).unwrap_or("00"),
            stamp.get(13..15).unwrap_or("00"),
            stamp.get(16..19).unwrap_or("000")
        ),
        _ => String::new(),
    }
}

/// The versions of the file `path`, newest first, (empty when the file has none).
///
/// # Errors
/// The versions folder exists and cannot be read.
pub fn list(path: &Path) -> Result<Vec<VersionEntry>> {
    let Some(folder) = folder_of(path).filter(|f| f.is_dir()) else {
        return Ok(Vec::new());
    };
    let mut names = names_in(&folder)?;
    names.sort_by(|a, b| b.cmp(a));
    let mut found = Vec::with_capacity(names.len());
    for name in names {
        let bytes = fs::read(folder.join(&name))?;
        found.push(VersionEntry {
            time: time_of(&name),
            size: bytes.len() as u64,
            preview: preview(&bytes),
            id: name,
        });
    }
    Ok(found)
}

/// The text of version `id` of the file `path`.
///
/// # Errors
/// `id` names no version of the file, or it cannot be read.
pub fn read(path: &Path, id: &str) -> Result<String> {
    let known = folder_of(path)
        .filter(|_| !id.contains('/') && !id.starts_with('.'))
        .map(|folder| folder.join(id))
        .filter(|file| file.is_file())
        .ok_or_else(|| Error::new(ErrorKind::NotFound, format!("no version {id}")))?;
    Ok(String::from_utf8_lossy(&fs::read(known)?).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local::replace;

    fn root() -> (tempfile::TempDir, std::path::PathBuf) {
        let guard = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(guard.path()).unwrap();
        (guard, root)
    }

    fn kept(root: &Path, file: &str) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(root.join(".versions").join(file))
            .map(|d| {
                d.map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        names
    }

    /// Write `text` over the file with the hash it has now.
    fn save(root: &Path, file: &str, text: &str) -> crate::local::Replaced {
        let base = crate::local::file_hash(&root.join(file)).ok();
        replace(root, file, text.as_bytes(), base.as_deref(), "test").unwrap()
    }

    #[test]
    fn a_write_over_different_content_keeps_exactly_the_old_bytes() {
        let (_guard, root) = root();
        save(&root, "deck.md", "one\n");
        assert!(
            kept(&root, "deck.md").is_empty(),
            "a first write has no version"
        );
        save(&root, "deck.md", "one\n");
        assert!(
            kept(&root, "deck.md").is_empty(),
            "an identical write has none"
        );
        save(&root, "deck.md", "two\n");
        let names = kept(&root, "deck.md");
        assert_eq!(names.len(), 1);
        assert!(names[0].rsplit('.').next() == Some("md") && names[0].contains("Z-"));
        let old = fs::read(root.join(".versions/deck.md").join(&names[0])).unwrap();
        assert_eq!(old, b"one\n");
        assert_eq!(fs::read_to_string(root.join("deck.md")).unwrap(), "two\n");
    }

    #[test]
    fn an_empty_save_over_content_leaves_the_content_restorable() {
        let (_guard, root) = root();
        save(&root, "deck.md", "# Talk\n");
        save(&root, "deck.md", "");
        assert_eq!(fs::read_to_string(root.join("deck.md")).unwrap(), "");
        let listed = list(&root.join("deck.md")).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(
            read(&root.join("deck.md"), &listed[0].id).unwrap(),
            "# Talk\n"
        );
        assert_eq!((listed[0].size, listed[0].preview.as_str()), (7, "# Talk"));
        // an empty file holds nothing to lose: the next save keeps no version of it
        save(&root, "deck.md", "again\n");
        assert_eq!(list(&root.join("deck.md")).unwrap().len(), 1);
    }

    #[test]
    fn the_twenty_first_version_prunes_the_oldest() {
        let (_guard, root) = root();
        for n in 0..=KEEP + 1 {
            save(&root, "a.txt", &format!("text {n}\n"));
            // the names carry milliseconds: keep each save in its own
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let listed = list(&root.join("a.txt")).unwrap();
        assert_eq!(listed.len(), KEEP);
        let newest = read(&root.join("a.txt"), &listed[0].id).unwrap();
        let oldest = read(&root.join("a.txt"), &listed[KEEP - 1].id).unwrap();
        assert_eq!(
            (newest.as_str(), oldest.as_str()),
            ("text 20\n", "text 1\n")
        );
    }

    #[test]
    fn the_outputs_sidecar_and_the_versions_themselves_are_never_versioned() {
        let (_guard, root) = root();
        fs::create_dir(root.join(".skyde")).unwrap();
        for file in ["deck.md.outputs.json", ".skyde/outputs.json"] {
            save(&root, file, "{}");
            save(&root, file, "{\"a\": 1}");
        }
        assert!(!root.join(".versions/deck.md.outputs.json").exists());
        assert!(!root.join(".skyde/.versions/outputs.json").exists());
        save(&root, "deck.md", "one");
        save(&root, "deck.md", "two");
        let id = kept(&root, "deck.md").remove(0);
        save(&root, &format!(".versions/deck.md/{id}"), "edited");
        assert!(!root.join(".versions/deck.md/.versions").exists());
    }

    #[test]
    fn a_failed_version_still_writes_the_file_and_says_why() {
        let (_guard, root) = root();
        save(&root, "deck.md", "one\n");
        // a plain file where the versions folder belongs: it cannot be made
        fs::remove_dir_all(root.join(".versions")).unwrap();
        fs::write(root.join(".versions"), "in the way").unwrap();
        let done = save(&root, "deck.md", "two\n");
        assert_eq!(fs::read_to_string(root.join("deck.md")).unwrap(), "two\n");
        assert!(done.version_error.is_some_and(|why| !why.is_empty()));
    }

    #[test]
    fn a_version_is_read_by_the_name_the_list_gave_and_no_other() {
        let (_guard, root) = root();
        save(&root, "deck.md", "one\n");
        save(&root, "deck.md", "two\n");
        let file = root.join("deck.md");
        let listed = list(&file).unwrap();
        assert_eq!(listed[0].time.len(), "2026-12-01T10:15:00.123Z".len());
        for bad in ["../deck.md", "nope", ".hidden", "a/b"] {
            assert!(read(&file, bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn each_write_adds_a_journal_line_with_sizes_and_caller_and_the_journal_stays_out_of_versions()
    {
        let (_guard, root) = root();
        let file = root.join("deck.md");
        replace(&root, "deck.md", b"abc", None, "write_file").unwrap();
        let base = crate::local::file_hash(&file).unwrap();
        replace(&root, "deck.md", b"", Some(&base), "host/write_file").unwrap();
        let text = fs::read_to_string(root.join(".versions/journal.log")).unwrap();
        let rows: Vec<Vec<&str>> = text.lines().map(|l| l.split('\t').collect()).collect();
        assert_eq!(rows.len(), 2);
        let pid = format!("pid={}", std::process::id());
        assert_eq!(
            rows[0][1..],
            ["deck.md", "-", "3", "write_file", pid.as_str()]
        );
        assert_eq!(
            rows[1][1..],
            ["deck.md", "3", "0", "host/write_file", pid.as_str()]
        );
        assert!(rows[0][0].ends_with('Z') && rows[0][0].len() == "2026-12-01T10:15:00.123Z".len());
        // the journal is not a version of the deck, and a write inside .versions adds no line
        assert_eq!(list(&file).unwrap().len(), 1);
        let version = kept(&root, "deck.md").remove(0);
        save(&root, &format!(".versions/deck.md/{version}"), "edited");
        assert_eq!(
            fs::read_to_string(root.join(".versions/journal.log")).unwrap(),
            text
        );
    }

    #[test]
    fn the_journal_keeps_the_newest_thousand_lines() {
        let (_guard, root) = root();
        for n in 0..JOURNAL_LINES + 5 {
            journal(&root.join("a.txt"), Some(n as u64), 1, "test").unwrap();
        }
        let text = fs::read_to_string(root.join(".versions/journal.log")).unwrap();
        let sizes: Vec<&str> = text
            .lines()
            .map(|l| l.split('\t').nth(2).unwrap())
            .collect();
        assert_eq!((sizes.len(), sizes[0]), (JOURNAL_LINES, "5"));
    }
}
