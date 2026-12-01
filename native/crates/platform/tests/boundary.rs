//! The host never names a plugin: no source file of this crate mentions the id of a plugin of
//! the repository or of the test fixtures (the Rust form of `test_plugin_boundaries`).

#![allow(clippy::unwrap_used, reason = "a failed unwrap is the test's failure")]

use std::fs;
use std::path::{Path, PathBuf};

/// The ids of the plugin folders under `plugins/` and `tests/fixtures/plugins/`.
fn plugin_ids(repository: &Path) -> Vec<String> {
    ["plugins", "tests/fixtures/plugins"]
        .iter()
        .filter_map(|folder| fs::read_dir(repository.join(folder)).ok())
        .flatten()
        .flatten()
        .filter(|entry| entry.path().join("manifest.json").is_file())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect()
}

/// True when `line` holds `id` as a whole word.
fn names(line: &str, id: &str) -> bool {
    line.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .any(|word| word == id)
}

fn sources(folder: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(folder).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            sources(&path, found);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            found.push(path);
        }
    }
}

#[test]
fn no_source_line_of_the_platform_crate_names_a_plugin() {
    let crate_folder = Path::new(env!("CARGO_MANIFEST_DIR"));
    let ids = plugin_ids(&crate_folder.join("../../.."));
    assert!(!ids.is_empty(), "the repository's plugins were not found");
    let mut files = Vec::new();
    sources(&crate_folder.join("src"), &mut files);
    let mut named = Vec::new();
    for file in files {
        for (number, line) in fs::read_to_string(&file).unwrap().lines().enumerate() {
            for id in ids.iter().filter(|id| names(line, id)) {
                named.push(format!("{}:{}: {id}", file.display(), number + 1));
            }
        }
    }
    assert_eq!(named, Vec::<String>::new());
}
