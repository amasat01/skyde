//! The window around the host: a Tauri window on the host's loopback page URL, the PDF export
//! behind the page's own `window.print()`, and the save panel for the page's downloads. Every
//! save ends with the page told where the file went (the `skyde-saved` event, detail `{path}`), and
//! `/api/app/reveal` shows that file in Finder.
//!
//! The host runs on a tokio runtime inside this process; the window is the only thing on the main
//! thread. The page needs no Tauri IPC: a script the window injects replaces `window.print` by a
//! request to the host's own route `/api/app/print`, which prints the web view natively, and the
//! guard of the host protects that route like every other.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use skyde_core::Registry;
use tauri::webview::{NewWindowFeatures, NewWindowResponse};
use tauri::{AppHandle, WebviewUrl, WebviewWindow, WebviewWindowBuilder, Wry};

/// Marks the page as running in the app window (`window.skydeAppWindow`) and replaces
/// `window.print`: the page's size comes from its print style, the request
/// carries the page's token, and `beforeprint` and `afterprint` frame the export as they frame the
/// browser's own. The size is the named `@page NAME { size: W H }` that a present element asks
/// for (`page: NAME`), else the unnamed `@page`: `WebKit`'s print operation has one paper size
/// and does not apply named pages itself.
const PRINT_SHIM: &str = r#"(() => {
  window.skydeAppWindow = true;
  // every style rule of the page's own sheets, nested ones (@media print) included
  const allRules = () => {
    const found = [];
    const walk = (rules) => {
      for (const rule of rules) {
        found.push(rule);
        if (rule.cssRules) walk(rule.cssRules);
      }
    };
    for (const sheet of document.styleSheets) {
      try {
        walk(sheet.cssRules);
      } catch {} // a sheet of another origin cannot be read, and states no page here
    }
    return found;
  };
  const sizeOf = (rule) => {
    const found = /size:\s*([\d.]+)px\s+([\d.]+)px/.exec(rule.cssText);
    return found ? { width: Number(found[1]), height: Number(found[2]) } : null;
  };
  const sheetSize = () => {
    const rules = allRules();
    const pages = rules.filter((rule) => rule instanceof CSSPageRule);
    // the names of the pages that an element on the page is placed on
    const used = new Set();
    for (const rule of rules) {
      const name = rule.style && rule.style.getPropertyValue("page");
      if (name && name !== "auto" && rule.selectorText && document.querySelector(rule.selectorText))
        used.add(name.trim());
    }
    const named = pages.find((rule) => used.has(rule.cssText.match(/^@page\s+([\w-]+)/)?.[1]));
    const unnamed = pages.find((rule) => /^@page\s*\{/.test(rule.cssText));
    return (named && sizeOf(named)) || (unnamed && sizeOf(unnamed)) || {};
  };
  const browserPrint = window.print.bind(window);
  window.print = async () => {
    const token = new URLSearchParams(location.search).get("token") || "";
    window.dispatchEvent(new Event("beforeprint"));
    try {
      const reply = await fetch(`/api/app/print?token=${encodeURIComponent(token)}`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ ...sheetSize(), name: document.title }),
      });
      if (reply.status === 404) return browserPrint();
      const answer = await reply.json();
      if (answer.path)
        window.dispatchEvent(new CustomEvent("skyde-saved", { detail: { path: answer.path } }));
    } finally {
      window.dispatchEvent(new Event("afterprint"));
    }
  };
})();"#;

/// The window and what the host's routes and the serving task need of it.
#[derive(Clone, Default)]
pub(crate) struct Shell {
    window: Arc<OnceLock<WebviewWindow>>,
    handle: Arc<OnceLock<AppHandle>>,
}

impl Shell {
    /// A shell whose `/api/app/*` routes (print, reveal, window, menu, icon, log, pick, fonts) are
    /// added to `registry` (macOS prints, has its menu bar, moves its title bar, draws its Dock icon,
    /// keeps the page's problems, opens Finder panels and lists its fonts natively; other systems
    /// have none of them, and the page's own `window.print` and File tab stay in use).
    pub(crate) fn new(registry: &mut Registry) -> Self {
        let shell = Self::default();
        #[cfg(target_os = "macos")]
        registry.routes(
            axum::Router::new()
                .route("/api/app/print", axum::routing::post(print))
                .route("/api/app/reveal", axum::routing::post(reveal))
                .layer(axum::Extension(Arc::clone(&shell.window)))
                .route("/api/app/window", axum::routing::post(crate::titlebar::act))
                .layer(axum::Extension(Arc::clone(&shell.window)))
                .route("/api/app/menu", axum::routing::post(crate::menu::set_pages))
                .route(
                    "/api/app/icon",
                    axum::routing::post(crate::dock::set_accent),
                )
                .route("/api/app/log", axum::routing::post(crate::pagelog::record))
                .route("/api/app/pick", axum::routing::post(crate::panel::route))
                .route("/api/app/fonts", axum::routing::get(crate::fonts::list))
                .layer(axum::Extension(Arc::new(crate::dock::Dock::default())))
                .layer(axum::Extension(Arc::clone(&shell.handle))),
        );
        #[cfg(not(target_os = "macos"))]
        let _ = registry;
        shell
    }

    /// End the application's event loop: the host stopped by itself (a signal).
    pub(crate) fn exit(&self) {
        if let Some(handle) = self.handle.get() {
            handle.exit(0);
        }
    }

    /// Open the window on `url` and run until it is closed; the exit code of the event loop.
    ///
    /// # Errors
    /// `url` is not a URL or the window cannot be built.
    pub(crate) fn run(&self, url: &str) -> Result<i32, String> {
        let url: tauri::Url = url
            .parse()
            .map_err(|error| format!("bad page URL {url}: {error}"))?;
        let shell = self.clone();
        let builder = tauri::Builder::default();
        #[cfg(target_os = "macos")]
        let builder = builder
            .on_menu_event(|app, event| crate::menu::on_event(app, &event))
            .on_window_event(crate::titlebar::on_window_event)
            .on_page_load(crate::titlebar::on_page_load);
        let app = builder
            .setup(move |app| {
                #[cfg(target_os = "macos")]
                crate::menu::install(app.handle())?;
                let handle = app.handle().clone();
                let window = WebviewWindowBuilder::new(app, "main", WebviewUrl::External(url))
                    .title("SkyDE")
                    .inner_size(1280.0, 800.0)
                    .initialization_script(PRINT_SHIM)
                    .on_new_window(move |url, features| open_popup(&handle, url, features))
                    .on_download(|webview, event| on_download(&webview, event));
                #[cfg(target_os = "macos")]
                let window = crate::titlebar::overlay(window)
                    .initialization_script(crate::titlebar::script());
                let window = window.build()?;
                // set once, here
                let _ = shell.window.set(window);
                let _ = shell.handle.set(app.handle().clone());
                Ok(())
            })
            .build(tauri::generate_context!())
            .map_err(|error| format!("cannot open the window: {error}"))?;
        Ok(app.run_return(|_, _| {}))
    }
}

/// The window the page opens with `window.open` (a plugin's second window, such as the presenter
/// view): a window of its own with the app's injected script, which `WebKit` would otherwise
/// build without it, so the page tells the window apart from a browser tab (the page log, the
/// download panel) there too.
fn open_popup(
    app: &AppHandle,
    url: tauri::Url,
    features: NewWindowFeatures,
) -> NewWindowResponse<Wry> {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let label = format!("popup-{}", COUNT.fetch_add(1, Ordering::Relaxed));
    let built = WebviewWindowBuilder::new(app, label, WebviewUrl::External(url))
        .window_features(features)
        .initialization_script(PRINT_SHIM)
        .on_download(|webview, event| on_download(&webview, event))
        .build();
    match built {
        Ok(window) => NewWindowResponse::Create { window },
        Err(error) => {
            eprintln!("skyde-host: the page's new window could not open: {error}");
            NewWindowResponse::Deny
        }
    }
}

/// `POST /api/app/print {width?, height?, name?}`: print the page to a PDF the user picks; the
/// answer is `{ok, cancelled?, error?}`.
#[cfg(target_os = "macos")]
async fn print(
    axum::Extension(window): axum::Extension<Arc<OnceLock<WebviewWindow>>>,
    body: axum::body::Bytes,
) -> axum::response::Response {
    use axum::http::StatusCode;
    use axum::response::{IntoResponse, Json};
    use serde_json::{Value, json};

    use crate::paper::PrintRequest;
    use crate::print::{Outcome, export_pdf};

    let request = serde_json::from_slice::<Value>(&body)
        .map_err(|error| error.to_string())
        .and_then(|body| PrintRequest::parse(&body));
    let request = match request {
        Ok(request) => request,
        Err(problem) => return (StatusCode::BAD_REQUEST, problem).into_response(),
    };
    let Some(window) = window.get() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            "the window is not open yet",
        )
            .into_response();
    };
    let (done, finished) = tokio::sync::oneshot::channel();
    let started = window.with_webview(move |platform| {
        export_pdf(&platform, request.paper, &request.file_name, done);
    });
    if let Err(error) = started {
        return (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()).into_response();
    }
    let answer = match finished.await {
        Ok(Outcome::Saved(path)) => json!({"ok": true, "path": path}),
        Ok(Outcome::Cancelled) => json!({"ok": false, "cancelled": true}),
        Ok(Outcome::Failed(error)) => json!({"ok": false, "error": error}),
        Err(_) => json!({"ok": false, "error": "the export ended without an answer"}),
    };
    Json(answer).into_response()
}

/// A download the page started (an `<a download>`: the pptx, a recording): saved where the user
/// picks in the save panel, the page's file name filled in; cancelling the panel drops it. When
/// it has been written the page is told where (`skyde-saved`), or why not (`skyde-save-failed`).
///
/// `WebKit` writes a download only where no file is, so a place whose file the user chose to
/// replace would fail: the download goes to a partial file beside it, which replaces the chosen
/// file once complete. A failed download leaves the chosen file as it was.
fn on_download(webview: &tauri::Webview, event: tauri::webview::DownloadEvent<'_>) -> bool {
    use tauri::webview::DownloadEvent;

    match event {
        #[cfg(target_os = "macos")]
        DownloadEvent::Requested { url, destination } => {
            let name = destination
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            let Some(chosen) = crate::saving::ask_destination(&name) else {
                return false;
            };
            let partial = partial_of(&chosen);
            // a partial file left by an earlier download that ended with the app is ours to drop
            let _ = std::fs::remove_file(&partial);
            pending_downloads().insert(url.to_string(), (partial.clone(), chosen));
            *destination = partial;
            true
        }
        DownloadEvent::Finished { url, path, success } => {
            // macOS names no path when a download finishes: the request's URL finds it
            let outcome = match pending_downloads().remove(url.as_str()) {
                Some(download) => finish_download(&download, success),
                None => match path {
                    Some(path) if success => Ok(path),
                    _ => return true, // not a download this window placed: nothing to tell
                },
            };
            let (name, detail) = match outcome {
                Ok(saved) => (
                    "skyde-saved",
                    serde_json::json!({ "path": saved.to_string_lossy() }),
                ),
                Err(error) => ("skyde-save-failed", serde_json::json!({ "error": error })),
            };
            // the page may be gone or reloading: then nobody is left to tell
            let _ = webview.eval(format!(
                "window.dispatchEvent(new CustomEvent(\"{name}\", {{ detail: {detail} }}))"
            ));
            true
        }
        _ => true,
    }
}

/// A download under way: the partial file it is written to and the place the user chose.
type Placed = (PathBuf, PathBuf);

/// The downloads under way, by the URL of their request.
fn pending_downloads() -> std::sync::MutexGuard<'static, HashMap<String, Placed>> {
    static PENDING: OnceLock<Mutex<HashMap<String, Placed>>> = OnceLock::new();
    PENDING
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The partial file a download to `chosen` is written to: beside it, so the final move is a
/// rename on one volume.
fn partial_of(chosen: &Path) -> PathBuf {
    let mut name = chosen.file_name().unwrap_or_default().to_os_string();
    name.push(".download");
    chosen.with_file_name(name)
}

/// Where a finished download was saved: its partial file moved over the place the user chose;
/// the reason when it failed (the partial file is then removed and the chosen file left as it
/// was).
fn finish_download((partial, chosen): &Placed, success: bool) -> Result<PathBuf, String> {
    let shown = chosen.display();
    if !success {
        let _ = std::fs::remove_file(partial);
        return Err(format!("{shown} could not be saved: the download failed"));
    }
    std::fs::rename(partial, chosen)
        .map(|()| chosen.clone())
        .map_err(|error| format!("{shown} could not be saved: {error}"))
}

/// `POST /api/app/reveal {path}`: show the saved file `path` selected in Finder.
#[cfg(target_os = "macos")]
async fn reveal(
    axum::Extension(window): axum::Extension<Arc<OnceLock<WebviewWindow>>>,
    axum::Json(body): axum::Json<serde_json::Value>,
) -> axum::http::StatusCode {
    use axum::http::StatusCode;

    let Some(path) = body["path"].as_str().map(str::to_owned) else {
        return StatusCode::BAD_REQUEST;
    };
    let Some(window) = window.get() else {
        return StatusCode::SERVICE_UNAVAILABLE;
    };
    match window.run_on_main_thread(move || crate::saving::reveal(&path)) {
        Ok(()) => StatusCode::NO_CONTENT,
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap is the test's failure")]

    use super::*;

    /// A folder of its own for one test, holding the file the user chose with its old content.
    fn chosen_file(test: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("skyde-download-{test}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let chosen = dir.join("deck.pptx");
        std::fs::write(&chosen, "old").unwrap();
        chosen
    }

    #[test]
    fn a_finished_download_replaces_the_file_the_user_chose_to_replace() {
        let chosen = chosen_file("replace");
        let partial = partial_of(&chosen);
        std::fs::write(&partial, "new").unwrap();
        let download = (partial.clone(), chosen.clone());
        assert_eq!(finish_download(&download, true).unwrap(), chosen);
        assert_eq!(std::fs::read_to_string(&chosen).unwrap(), "new");
        assert!(!partial.exists());
    }

    #[test]
    fn a_failed_download_keeps_the_old_file_and_says_which() {
        let chosen = chosen_file("failed");
        let partial = partial_of(&chosen);
        std::fs::write(&partial, "half").unwrap();
        let download = (partial.clone(), chosen.clone());
        let error = finish_download(&download, false).unwrap_err();
        assert!(error.contains("deck.pptx could not be saved"), "{error}");
        assert_eq!(std::fs::read_to_string(&chosen).unwrap(), "old");
        assert!(!partial.exists());
    }
}
