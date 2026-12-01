//! The native Finder panels that ask the user for a file or a folder, or where a new file goes: the
//! one implementation behind the File menu's entries and the page's `POST /api/app/pick` route.
//!
//! The panel is modal and `AppKit` allows it only on the main thread: the menu handler already
//! runs there, the route hands the work over with `run_on_main_thread` and waits for the answer.

use std::sync::{Arc, OnceLock};

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use objc2::MainThreadMarker;
use objc2_app_kit::{NSModalResponseOK, NSOpenPanel, NSSavePanel};
use objc2_foundation::{NSArray, NSString};
use serde_json::{Value, json};
use tauri::AppHandle;

/// What the panel is asked for: a file, a folder (which the user may also create), either (the
/// File menu's Open, which takes a deck or a folder; the page's route asks for one kind), or the
/// place of a new file (the save panel, which asks before replacing a file).
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub(crate) enum Kind {
    File,
    Folder,
    Either,
    Save,
}

/// One request for the panel.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Pick {
    kind: Kind,
    /// The message the panel shows above the list.
    title: String,
    /// The file extensions (without the dot) the panel enables; empty enables every file.
    extensions: Vec<String>,
    /// The file name a save panel suggests; empty for the other kinds.
    name: String,
}

impl Pick {
    /// A request for `kind` with the message `title` and no extension filter.
    pub(crate) fn new(kind: Kind, title: &str) -> Self {
        Self {
            kind,
            title: title.to_owned(),
            extensions: Vec::new(),
            name: String::new(),
        }
    }

    /// The same request, enabling only the files with the extension `extension` (no dot).
    pub(crate) fn only(mut self, extension: &str) -> Self {
        self.extensions = vec![extension.to_owned()];
        self
    }

    /// Read the page's `{kind: "file" | "folder" | "save", title, extensions?, name?}`; `name` is
    /// the file name a save panel suggests.
    ///
    /// # Errors
    /// `kind` is none of them, `title` is missing or empty, `extensions` is not a list of names,
    /// or a save names no file.
    pub(crate) fn parse(body: &Value) -> Result<Self, String> {
        let kind = match body["kind"].as_str() {
            Some("file") => Kind::File,
            Some("folder") => Kind::Folder,
            Some("save") => Kind::Save,
            other => {
                return Err(format!(
                    "`kind` must be \"file\", \"folder\" or \"save\", not {other:?}"
                ));
            }
        };
        let name = match (kind, body["name"].as_str()) {
            (Kind::Save, Some(name)) if !name.is_empty() => name.to_owned(),
            (Kind::Save, _) => return Err("a save needs the suggested file `name`".into()),
            _ => String::new(),
        };
        let title = body["title"]
            .as_str()
            .filter(|title| !title.is_empty())
            .ok_or("the request needs a non-empty `title`")?
            .to_owned();
        let extensions = match &body["extensions"] {
            Value::Null => Vec::new(),
            Value::Array(names) => names
                .iter()
                .map(|name| {
                    name.as_str()
                        .map(|name| name.trim_start_matches('.').to_owned())
                        .filter(|name| !name.is_empty())
                        .ok_or_else(|| format!("`extensions` holds names such as \"md\": {name}"))
                })
                .collect::<Result<_, _>>()?,
            other => return Err(format!("`extensions` is a list of names, not {other}")),
        };
        Ok(Self {
            kind,
            title,
            extensions,
            name,
        })
    }
}

/// Ask with the native open panel, or the save panel for `Kind::Save`; the chosen path, none when
/// the user cancels. Main thread only.
pub(crate) fn pick(mtm: MainThreadMarker, request: &Pick) -> Option<String> {
    let panel: objc2::rc::Retained<NSSavePanel> = if request.kind == Kind::Save {
        let save = NSSavePanel::savePanel(mtm);
        save.setNameFieldStringValue(&NSString::from_str(&request.name));
        save.setCanCreateDirectories(true);
        save
    } else {
        let open = NSOpenPanel::openPanel(mtm);
        open.setCanChooseFiles(request.kind != Kind::Folder);
        open.setCanChooseDirectories(request.kind != Kind::File);
        open.setCanCreateDirectories(request.kind == Kind::Folder);
        open.setAllowsMultipleSelection(false);
        objc2::rc::Retained::into_super(open)
    };
    panel.setMessage(Some(&NSString::from_str(&request.title)));
    if !request.extensions.is_empty() {
        let names: Vec<_> = request
            .extensions
            .iter()
            .map(|name| NSString::from_str(name))
            .collect();
        #[allow(
            deprecated,
            reason = "the replacement takes UTType objects, which need a binding this app lacks"
        )]
        panel.setAllowedFileTypes(Some(&NSArray::from_retained_slice(&names)));
    }
    if panel.runModal() != NSModalResponseOK {
        return None;
    }
    panel.URL()?.path().map(|path| path.to_string())
}

/// `POST /api/app/pick {kind, title, extensions?}`: the Finder panel; answers `{path}`, 204 when
/// the user cancelled, 400 for another body.
pub(crate) async fn route(
    axum::Extension(handle): axum::Extension<Arc<OnceLock<AppHandle>>>,
    body: axum::body::Bytes,
) -> Response {
    let request = serde_json::from_slice::<Value>(&body)
        .map_err(|error| error.to_string())
        .and_then(|body| Pick::parse(&body));
    let request = match request {
        Ok(request) => request,
        Err(problem) => return (StatusCode::BAD_REQUEST, problem).into_response(),
    };
    let Some(app) = handle.get() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            "the window is not open yet",
        )
            .into_response();
    };
    let (done, chosen) = tokio::sync::oneshot::channel();
    let sent = app.run_on_main_thread(move || {
        let path = MainThreadMarker::new().and_then(|mtm| pick(mtm, &request));
        // the page may have gone away while the panel was open: nobody is left to answer
        let _ = done.send(path);
    });
    if let Err(error) = sent {
        return (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()).into_response();
    }
    match chosen.await {
        Ok(Some(path)) => axum::Json(json!({ "path": path })).into_response(),
        Ok(None) => StatusCode::NO_CONTENT.into_response(),
        Err(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            "the panel ended without an answer",
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_is_read_with_its_extensions_cleaned() {
        let body = json!({"kind": "file", "title": "Open a deck", "extensions": [".md", "txt"]});
        assert_eq!(
            Pick::parse(&body),
            Ok(Pick {
                kind: Kind::File,
                title: "Open a deck".into(),
                extensions: vec!["md".into(), "txt".into()],
                name: String::new(),
            })
        );
        let save = json!({"kind": "save", "title": "Save the deck", "name": "Untitled.md"});
        assert_eq!(
            Pick::parse(&save).map(|pick| (pick.kind, pick.name)),
            Ok((Kind::Save, "Untitled.md".into()))
        );
        assert_eq!(
            Pick::parse(&json!({"kind": "folder", "title": "Folder"})),
            Ok(Pick::new(Kind::Folder, "Folder"))
        );
    }

    #[test]
    fn a_request_with_another_kind_title_or_extensions_is_refused() {
        for body in [
            json!({"title": "x"}),
            json!({"kind": "both", "title": "x"}),
            json!({"kind": "file"}),
            json!({"kind": "file", "title": ""}),
            json!({"kind": "file", "title": "x", "extensions": "md"}),
            json!({"kind": "file", "title": "x", "extensions": [1]}),
            json!({"kind": "file", "title": "x", "extensions": ["."]}),
            json!({"kind": "save", "title": "x"}),
            json!({"kind": "save", "title": "x", "name": ""}),
        ] {
            assert!(Pick::parse(&body).is_err(), "{body}");
        }
    }
}
