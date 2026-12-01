//! Making a workspace from a plain document: its files, its snapshots as the first versions.
//!
//! The document's plugin names what is copied; this module makes the folder and copies. The
//! original and everything it references stay where they are; the workspace gets copies.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::Value;
use skyde_core::error::{Error, Result};

use skyde_core::Host;

use crate::layout::start_workspace;
use crate::local::real_path;
use crate::local::{tree_files, write_atomic};
use crate::state;
use crate::workspace::{COMMENTS, OUTPUTS, Workspace};

/// A workspace's own files and folders: a document may not bring files of these names.
const RESERVED: [&str; 4] = ["README.md", ".gitignore", ".skyde", ".git"];

/// What a plugin says a workspace made from a document copies.
pub struct Plan {
    /// Every file of the workspace: its path there, and where it is copied from.
    pub files: BTreeMap<String, PathBuf>,
    /// The document's earlier versions as (name, text), oldest first.
    pub history: Vec<(String, String)>,
    /// The document's text now.
    pub text: String,
    /// Where the document's cell outputs are (copied when the file exists).
    pub outputs: PathBuf,
    /// Where the document's comments are (copied when the file exists).
    pub comments: PathBuf,
}

/// The answer of the plugin that owns `document` (absolute) to `<id>/<method>`, with `document`
/// given as its path relative to the open folder and `extra` merged into the parameters.
///
/// # Errors
/// No plugin reads the file, it lies outside the open folder, or the service refused.
pub async fn ask(host: &Host, document: &Path, method: &str, extra: Value) -> Result<Value> {
    let plugins = host
        .plugins
        .get()
        .ok_or_else(|| Error::refused("no plugins are available"))?;
    let name = document
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let owner = plugins
        .owner(&document.to_string_lossy())
        .ok_or_else(|| Error::refused(format!("{name}: no plugin reads this kind of file")))?;
    let root = state::root_folder(host)?;
    let Ok(relative) = real_path(document)
        .strip_prefix(&root)
        .map(Path::to_path_buf)
    else {
        return Err(Error::refused(format!(
            "{}: outside the workspace folder {}",
            document.display(),
            root.display()
        )));
    };
    let mut params = serde_json::json!({"path": relative.to_string_lossy()});
    if let (Some(into), Some(from)) = (params.as_object_mut(), extra.as_object()) {
        into.extend(from.clone());
    }
    plugins.call(&owner, method, params).await
}

fn pairs(answer: &Value, key: &str) -> Result<Vec<(String, String)>> {
    let bad = || Error::refused(format!("the plugin's answer has no usable `{key}`"));
    answer[key]
        .as_array()
        .ok_or_else(bad)?
        .iter()
        .map(|row| Some((row[0].as_str()?.to_owned(), row[1].as_str()?.to_owned())))
        .collect::<Option<Vec<_>>>()
        .ok_or_else(bad)
}

impl Plan {
    /// What the owning plugin says a workspace made from `document` copies.
    ///
    /// # Errors
    /// The plugin cannot be asked, or its answer is not a plan.
    pub async fn of(host: &Host, document: &Path) -> Result<Self> {
        Self::from_answer(&ask(host, document, "files", serde_json::json!({})).await?)
    }

    /// The plan from the plugin's `files` answer: its files and each of its trees, walked here
    /// with the host's own skip list.
    ///
    /// # Errors
    /// The answer lacks a part, or a tree cannot be read.
    pub fn from_answer(answer: &Value) -> Result<Self> {
        let mut files: BTreeMap<String, PathBuf> = pairs(answer, "files")?
            .into_iter()
            .map(|(rel, source)| (rel, PathBuf::from(source)))
            .collect();
        for (rel, folder) in pairs(answer, "trees")? {
            for (inner, full) in tree_files(Path::new(&folder))? {
                files.insert(format!("{rel}/{inner}"), full);
            }
        }
        let text = answer["text"]
            .as_str()
            .ok_or_else(|| Error::refused("the plugin's answer has no `text`"))?;
        let side =
            |name: &str| PathBuf::from(answer["sidecars"][name].as_str().unwrap_or_default());
        Ok(Self {
            files,
            history: pairs(answer, "history")?,
            text: text.to_owned(),
            outputs: side("outputs"),
            comments: side("comments"),
        })
    }
}

/// Make the workspace at `folder` from `document`, as `plan` describes it; it is returned, open.
/// The first versions are the snapshots, oldest first (one identical to the one before adds
/// none), then the document as it is now with its files and its sidecars (those that exist)
/// moved into `.skyde/`. Nothing of the original is touched.
///
/// # Errors
/// A file name clashes with the workspace's own, the folder is busy, or a copy or git failed.
pub async fn make_workspace(folder: &str, document: &Path, plan: &Plan) -> Result<Workspace> {
    let name = Path::new(folder)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let own_deck = format!("{name}.md");
    let clash = plan.files.keys().find(|rel| {
        let first = rel.split('/').next().unwrap_or_default();
        RESERVED.contains(&first) || first == own_deck
    });
    if let Some(clash) = clash {
        return Err(Error::refused(format!(
            "{clash} is a file name a workspace keeps for itself: rename it"
        )));
    }
    let first_text = plan.history.first().map(|(_, text)| text.as_str());
    let (workspace, undo) = start_workspace(folder, first_text).await?;
    let deck = workspace.path(&workspace.open()[0]);
    for (version, text) in &plan.history {
        write_atomic(&deck, text.as_bytes())?;
        workspace.save_version(version).await?;
    }
    write_atomic(&deck, plan.text.as_bytes())?;
    for (rel, source) in &plan.files {
        let destination = workspace.path(rel);
        if let Some(parent) = destination.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::copy(source, destination)?;
    }
    for (source, rel) in [(&plan.outputs, OUTPUTS), (&plan.comments, COMMENTS)] {
        if source.is_file() {
            std::fs::copy(source, workspace.path(rel))?;
        }
    }
    let original = document
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    workspace
        .save_version(&format!("Create the workspace from {original}"))
        .await?;
    undo.done();
    Ok(workspace)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap is the test's failure")]

    use std::sync::{Arc, Mutex};

    use futures::future::BoxFuture;
    use serde_json::json;
    use skyde_core::shared::Plugins;
    use skyde_core::{Config, Registry};

    use super::*;

    /// A plugin registry of one plugin, `deck`, that owns `.md` files and records its calls.
    struct Fake(Mutex<Vec<(String, Value)>>);

    impl Plugins for Fake {
        fn owner(&self, path: &str) -> Option<String> {
            Path::new(path)
                .extension()
                .is_some_and(|e| e == "md")
                .then(|| "deck".to_owned())
        }

        fn check_open(&self, _path: &str, _named: Option<&str>) -> Result<()> {
            Ok(())
        }

        fn call<'a>(
            &'a self,
            _p: &'a str,
            method: &'a str,
            params: Value,
        ) -> BoxFuture<'a, Result<Value>> {
            self.0.lock().unwrap().push((method.to_owned(), params));
            Box::pin(async { Ok(json!({"ok": true})) })
        }
    }

    #[tokio::test]
    async fn the_owning_plugin_is_asked_with_the_path_relative_to_the_open_folder() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        std::fs::write(root.join("talk.md"), "").unwrap();
        let config = Config {
            frontend: "f".into(),
            token: "t".into(),
            state_dir: root.clone(),
            deck: None,
            plugins: "p".into(),
            share_bind: None,
            appearance: false,
            open_window: false,
            python: "python3".into(),
        };
        let host = Host::new(config, Registry::default());
        host.opened.lock().unwrap().root = Some(root.clone());
        let fake = Arc::new(Fake(Mutex::default()));
        let _ = host.plugins.set(Arc::clone(&fake) as Arc<dyn Plugins>);
        ask(
            &host,
            &root.join("talk.md"),
            "carry_trust",
            json!({"to": "/x"}),
        )
        .await
        .unwrap();
        assert_eq!(
            fake.0.lock().unwrap()[0],
            (
                // the bare method: the platform part names it `<plugin>/<method>` (Plugins::call)
                "carry_trust".to_owned(),
                json!({"path": "talk.md", "to": "/x"})
            )
        );
        let none = ask(&host, &root.join("notes.txt"), "files", json!({}))
            .await
            .unwrap_err();
        assert_eq!(
            none.to_string(),
            "notes.txt: no plugin reads this kind of file"
        );
        let outside = ask(&host, Path::new("/elsewhere/a.md"), "files", json!({}))
            .await
            .unwrap_err();
        assert!(outside.to_string().contains("outside the workspace folder"));
    }

    #[test]
    fn a_plan_lists_the_files_and_walks_the_trees_without_the_skipped_folders() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["assets/a.png", "assets/node_modules/x.js", "assets/.git/h"] {
            let path = dir.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "x").unwrap();
        }
        let answer = json!({
            "files": [["talk.css", "/src/talk.css"]],
            "trees": [["assets", dir.path().join("assets")]],
            "history": [["v1", "# one"]], "text": "# two",
            "sidecars": {"outputs": "/o", "comments": "/c"},
        });
        let plan = Plan::from_answer(&answer).unwrap();
        let names: Vec<_> = plan.files.keys().map(String::as_str).collect();
        assert_eq!(names, ["assets/a.png", "talk.css"]);
        assert_eq!(plan.history, [("v1".to_owned(), "# one".to_owned())]);
        assert!(Plan::from_answer(&json!({"files": []})).is_err());
    }
}
