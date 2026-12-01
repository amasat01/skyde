//! The plugin registry: the plugins found in `<plugins>/<id>/manifest.json`, and the folders
//! that were skipped with their reason.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::Linked;
use crate::manifest::check_manifest;

/// A plugin whose manifest passed validation.
#[derive(Debug, Clone)]
pub(crate) struct Plugin {
    /// The plugin's id (its folder name).
    pub(crate) id: String,
    /// The plugin's folder, absolute: a service starts in it from another working folder.
    pub(crate) folder: PathBuf,
    /// The manifest as read.
    pub(crate) manifest: Value,
}

impl Plugin {
    /// The paths of the manifest's `styles` on this Mac (inside `page/`), in order.
    pub(crate) fn stylesheets(&self) -> Vec<PathBuf> {
        let page = self.folder.join("page");
        let styles = self.manifest["styles"].as_array().into_iter().flatten();
        styles
            .filter_map(Value::as_str)
            .map(|style| page.join(style))
            .collect()
    }

    /// True when the manifest has a `service` member: the plugin has a service half.
    pub(crate) fn has_service(&self) -> bool {
        self.manifest
            .get("service")
            .is_some_and(|service| !service.is_null())
    }

    /// What the trust list calls the plugin's service: its id and version.
    pub(crate) fn trust_name(&self) -> String {
        let version = self.manifest["version"].as_str().unwrap_or("");
        format!("plugin {} {version}", self.id)
    }

    /// The manifest `files` entry whose glob matches the name of `path`.
    fn file_kind(&self, path: &str) -> Option<&Value> {
        let name = path.rsplit('/').next().unwrap_or(path);
        let files = self.manifest["files"].as_array()?;
        files
            .iter()
            .find(|entry| fnmatch(entry["glob"].as_str().unwrap_or_default(), name))
    }

    /// The manifest entry of tool `name`.
    pub(crate) fn tool(&self, name: &str) -> Option<&Value> {
        let tools = self.manifest["tools"].as_array()?;
        tools.iter().find(|tool| tool["name"] == name)
    }

    /// True when the plugin has a page half (`page/index.js`).
    pub(crate) fn has_page(&self) -> bool {
        self.folder.join("page").join("index.js").is_file()
    }
}

/// The plugins of one folder, in folder-name order.
#[derive(Debug, Default)]
pub(crate) struct Plugins {
    plugins: Vec<Plugin>,
    skipped: Vec<Value>,
}

impl Plugins {
    /// Read every `<folder>/<id>/manifest.json`; a missing folder holds no plugin. A refused
    /// folder is kept in the skipped list and its reason printed as `plugin skipped: ...`, in
    /// the line the harness looks for before the host's URL line.
    pub(crate) fn discover(folder: &Path, linked: Linked) -> Self {
        // a relative `--plugins` names a folder under the host's working folder
        let folder = std::path::absolute(folder).unwrap_or_else(|_| folder.to_owned());
        let mut names: Vec<String> = std::fs::read_dir(&folder)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|entry| entry.path().is_dir())
            .filter_map(|entry| entry.file_name().into_string().ok())
            .collect();
        names.sort();
        let mut found = Self::default();
        for name in names {
            match load(&name, &folder.join(&name), linked) {
                Ok(plugin) => found.plugins.push(plugin),
                Err(reason) => {
                    eprintln!("plugin skipped: {reason}");
                    found.skipped.push(json!({"folder": name, "error": reason}));
                }
            }
        }
        found
    }

    /// The loaded plugin `id`.
    pub(crate) fn get(&self, id: &str) -> Option<&Plugin> {
        self.plugins.iter().find(|plugin| plugin.id == id)
    }

    /// Every plugin tool with its plugin, in plugin order.
    pub(crate) fn tools(&self) -> Vec<(&Plugin, &Value)> {
        self.plugins
            .iter()
            .flat_map(|plugin| {
                plugin.manifest["tools"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(move |tool| (plugin, tool))
            })
            .collect()
    }

    /// The plugin whose `files` glob matches the name of `path`. A plugin without a page owns
    /// documents too: this answers who reads a document's cells and references.
    pub(crate) fn owner(&self, path: &str) -> Option<&Plugin> {
        self.plugins
            .iter()
            .find(|plugin| plugin.file_kind(path).is_some())
    }

    /// Whether `path` may open as a document, as its owner's kind when `named` is none, or as
    /// the kind `named` (`<plugin>.<kind>`).
    ///
    /// # Errors
    /// No plugin reads the file, its kind opens only when named, or `named` is not a kind of a
    /// plugin; each refusal names the way out.
    pub(crate) fn check_open(&self, path: &str, named: Option<&str>) -> Result<(), String> {
        let name = path.rsplit('/').next().unwrap_or(path);
        let Some(named) = named else {
            let plugin = self
                .owner(path)
                .ok_or_else(|| format!("{name}: no plugin reads this kind of file"))?;
            let entry = plugin.file_kind(path).unwrap_or(&Value::Null);
            if entry["claim"] == "explicit" {
                return Err(format!(
                    "{name}: a {} opens only as {}.{}; give `as`",
                    entry["label"].as_str().unwrap_or_default(),
                    plugin.id,
                    entry["kind"].as_str().unwrap_or_default()
                ));
            }
            return Ok(());
        };
        let (id, kind) = named.split_once('.').unwrap_or((named, ""));
        let files = self
            .get(id)
            .and_then(|plugin| plugin.manifest["files"].as_array());
        let entry = files.and_then(|files| files.iter().find(|entry| entry["kind"] == kind));
        let Some(entry) = entry else {
            return Err(format!("{named}: no plugin has this file kind"));
        };
        let glob = entry["glob"].as_str().unwrap_or_default();
        if fnmatch(glob, name) {
            Ok(())
        } else {
            Err(format!("{name}: not a {named} file ({glob})"))
        }
    }

    /// The body of `GET /api/plugins`: the valid manifests, each with `page` (whether the
    /// plugin has a page half to load), and the skipped folders.
    pub(crate) fn listing(&self) -> Value {
        let manifests: Vec<Value> = self
            .plugins
            .iter()
            .map(|plugin| {
                let mut manifest = plugin.manifest.clone();
                manifest["page"] = plugin.has_page().into();
                manifest
            })
            .collect();
        json!({"plugins": manifests, "skipped": self.skipped})
    }
}

/// True when `text` matches the shell-style `pattern` exactly, case-sensitively: `*` any run,
/// `?` one character, `[abc]`, `[a-z]` and `[!abc]` one of a set.
fn fnmatch(pattern: &str, text: &str) -> bool {
    let (pattern, text): (Vec<char>, Vec<char>) =
        (pattern.chars().collect(), text.chars().collect());
    matches_from(&pattern, &text)
}

fn matches_from(pattern: &[char], text: &[char]) -> bool {
    let Some((&first, rest)) = pattern.split_first() else {
        return text.is_empty();
    };
    match first {
        '*' => (0..=text.len()).any(|skip| matches_from(rest, &text[skip..])),
        '?' => !text.is_empty() && matches_from(rest, &text[1..]),
        '[' => match (text.first(), class_end(pattern)) {
            (Some(&c), Some(end)) => {
                in_class(&pattern[1..end], c) && matches_from(&pattern[end + 1..], &text[1..])
            }
            (_, None) => text.first() == Some(&'[') && matches_from(rest, &text[1..]),
            _ => false,
        },
        literal => text.first() == Some(&literal) && matches_from(rest, &text[1..]),
    }
}

/// The index of the `]` that closes the class opening `pattern`, if there is one.
fn class_end(pattern: &[char]) -> Option<usize> {
    let start = if pattern.get(1) == Some(&'!') { 3 } else { 2 };
    (start..pattern.len()).find(|&at| pattern[at] == ']')
}

fn in_class(set: &[char], c: char) -> bool {
    let (negated, set) = match set.split_first() {
        Some(('!', rest)) => (true, rest),
        _ => (false, set),
    };
    let mut found = false;
    let mut at = 0;
    while at < set.len() {
        if set.get(at + 1) == Some(&'-') && at + 2 < set.len() {
            found |= (set[at]..=set[at + 2]).contains(&c);
            at += 3;
        } else {
            found |= set[at] == c;
            at += 1;
        }
    }
    found != negated
}

/// Read and validate one plugin folder; the error is the reason it is skipped (a linked service
/// half this app does not carry is one).
fn load(name: &str, folder: &Path, linked: Linked) -> Result<Plugin, String> {
    let manifest = std::fs::read_to_string(folder.join("manifest.json"))
        .map_err(|error| error.to_string())
        .and_then(|text| serde_json::from_str::<Value>(&text).map_err(|error| error.to_string()))
        .map_err(|error| format!("plugin {name}: manifest.json cannot be read: {error}"))?;
    check_manifest(&manifest, name)?;
    if let Some(half) = manifest["service"]["linked"].as_str()
        && !linked.iter().any(|(carried, _)| *carried == half)
    {
        return Err(format!(
            "plugin {name}: its service half {half} is not linked into this app"
        ));
    }
    Ok(Plugin {
        id: name.to_owned(),
        folder: folder.to_path_buf(),
        manifest,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap is the test's failure")]

    use super::*;

    fn write(folder: &Path, relative: &str, text: &str) {
        let path = folder.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn scratch(name: &str) -> PathBuf {
        static MADE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let number = MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!(
            "skyde-platform-{name}-{}-{number}",
            std::process::id()
        ));
        drop(std::fs::remove_dir_all(&folder));
        folder
    }

    fn idle(_: tokio::io::DuplexStream) -> futures::future::BoxFuture<'static, ()> {
        Box::pin(async {})
    }

    #[test]
    fn a_plugin_whose_linked_half_the_app_does_not_carry_is_skipped_by_name() {
        let root = scratch("linked");
        let manifest = |id: &str, half: &str| {
            json!({"id": id, "contract": 1, "version": "1", "name": "L",
                   "service": {"placement": "local", "linked": half}})
            .to_string()
        };
        write(&root, "carried/manifest.json", &manifest("carried", "here"));
        write(
            &root,
            "missing/manifest.json",
            &manifest("missing", "elsewhere"),
        );
        let found = Plugins::discover(&root, &[("here", idle)]);
        let listing = found.listing();
        assert_eq!(listing["plugins"][0]["id"], "carried");
        assert_eq!(listing["plugins"].as_array().unwrap().len(), 1);
        assert_eq!(
            listing["skipped"][0]["error"],
            "plugin missing: its service half elsewhere is not linked into this app"
        );
    }

    #[test]
    fn a_refused_folder_is_listed_and_the_others_still_load() {
        let root = scratch("discover");
        let good = r#"{"id":"good","contract":1,"version":"1","name":"G"}"#;
        write(&root, "good/manifest.json", good);
        write(&root, "good/page/index.js", "");
        write(&root, "broken/manifest.json", "{not json");
        write(&root, "plain/manifest.json", &good.replace("good", "plain"));
        let found = Plugins::discover(&root, &[]);
        let listing = found.listing();
        let loaded: Vec<(&str, bool)> = listing["plugins"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| (m["id"].as_str().unwrap(), m["page"].as_bool().unwrap()))
            .collect();
        assert_eq!(loaded, [("good", true), ("plain", false)]);
        assert_eq!(listing["skipped"][0]["folder"], "broken");
        assert!(
            listing["skipped"][0]["error"]
                .as_str()
                .unwrap()
                .starts_with("plugin broken: manifest.json cannot be read")
        );
        drop(std::fs::remove_dir_all(&root));
    }

    fn sample() -> Plugins {
        let root = scratch("kinds");
        let manifest = r#"{"id":"kinds","contract":1,"version":"1","name":"K","files":[
            {"kind":"note","glob":"*.note","label":"Note"},
            {"kind":"deep","glob":"d?[0-9].txt","label":"Deep file","claim":"explicit"}]}"#;
        write(&root, "kinds/manifest.json", manifest);
        let found = Plugins::discover(&root, &[]);
        drop(std::fs::remove_dir_all(&root));
        assert_eq!(found.listing()["skipped"], json!([]));
        found
    }

    #[test]
    fn a_file_is_owned_by_the_plugin_whose_glob_matches_its_name() {
        let found = sample();
        assert_eq!(
            found.owner("sub/a.note").map(|p| p.id.as_str()),
            Some("kinds")
        );
        assert!(found.owner("script.py").is_none());
        assert!(found.owner("dx5.txt").is_some() && found.owner("dxx.txt").is_none());
    }

    #[test]
    fn opening_as_a_document_is_refused_by_name_with_the_way_out() {
        let found = sample();
        assert_eq!(found.check_open("a.note", None), Ok(()));
        assert_eq!(found.check_open("a.note", Some("kinds.note")), Ok(()));
        let refused = |path, named| found.check_open(path, named).unwrap_err();
        assert_eq!(
            refused("a.py", None),
            "a.py: no plugin reads this kind of file"
        );
        assert_eq!(
            refused("dx5.txt", None),
            "dx5.txt: a Deep file opens only as kinds.deep; give `as`"
        );
        assert_eq!(
            refused("a.py", Some("kinds.nope")),
            "kinds.nope: no plugin has this file kind"
        );
        assert_eq!(
            refused("a.py", Some("kinds.note")),
            "a.py: not a kinds.note file (*.note)"
        );
    }

    #[test]
    fn a_missing_folder_holds_no_plugin() {
        let found = Plugins::discover(&scratch("missing"), &[]);
        assert_eq!(found.listing(), json!({"plugins": [], "skipped": []}));
    }
}
