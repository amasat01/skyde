//! The page's own problems, kept in a file: the release app has no developer console, so an error
//! thrown in the page, a promise nobody caught, or a stretch in which the page's main thread did
//! not run would otherwise leave no trace.
//!
//! The page sends each one through the guarded route `POST /api/app/log {kind, message, detail?}`
//! (`frontend/pagelog.js`); the app appends it as one JSON line to `page.log` in its log folder
//! (`~/Library/Logs/<bundle identifier>/`). The file keeps its last megabyte: when it grows past
//! that it becomes `page.log.1` and a new one starts.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use tauri::{AppHandle, Manager};

/// Size past which the log is moved aside and a new one begun.
const KEEP_BYTES: u64 = 1 << 20;
/// Longest message or detail kept, in characters: a stack is a few kilobytes at most.
const MAX_TEXT: usize = 8000;
/// The kinds the page sends.
const KINDS: [&str; 3] = ["error", "rejection", "stall"];

/// One entry as the page sends it.
#[derive(Debug, PartialEq, Eq)]
struct Entry {
    kind: String,
    message: String,
    detail: String,
}

impl Entry {
    /// Read `{kind, message, detail?}`; long texts are cut to `MAX_TEXT` characters.
    ///
    /// # Errors
    /// The kind is not one of `KINDS`, or there is no message.
    fn parse(body: &Value) -> Result<Self, String> {
        let text = |key: &str| body.get(key).and_then(Value::as_str).map(cut);
        let kind = text("kind").filter(|kind| KINDS.contains(&kind.as_str()));
        let (Some(kind), Some(message)) = (kind, text("message")) else {
            return Err(format!(
                "the body needs {{kind: one of {KINDS:?}, message, detail?}}"
            ));
        };
        Ok(Self {
            kind,
            message,
            detail: text("detail").unwrap_or_default(),
        })
    }

    /// The line written for this entry at `seconds` since the Unix epoch.
    fn line(&self, seconds: f64) -> String {
        json!({"t": seconds, "kind": self.kind, "message": self.message, "detail": self.detail})
            .to_string()
    }
}

/// `text` cut to at most `MAX_TEXT` characters.
fn cut(text: &str) -> String {
    text.chars().take(MAX_TEXT).collect()
}

/// Append `line` to the log at `path`, moving a full log aside first.
///
/// # Errors
/// The folder or the file cannot be written.
fn append(path: &Path, line: &str) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    if std::fs::metadata(path).is_ok_and(|meta| meta.len() > KEEP_BYTES) {
        std::fs::rename(path, path.with_extension("log.1"))?;
    }
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    writeln!(file, "{line}")
}

/// Writes are one at a time, so two lines never interleave.
static WRITING: Mutex<()> = Mutex::new(());

/// `POST /api/app/log {kind, message, detail?}`: keep one of the page's problems; answers 204.
pub(crate) async fn record(
    axum::Extension(handle): axum::Extension<Arc<OnceLock<AppHandle>>>,
    body: axum::body::Bytes,
) -> Response {
    let entry = match serde_json::from_slice::<Value>(&body)
        .map_err(|error| error.to_string())
        .and_then(|body| Entry::parse(&body))
    {
        Ok(entry) => entry,
        Err(problem) => return (StatusCode::BAD_REQUEST, problem).into_response(),
    };
    let Some(folder) = handle.get().and_then(|app| app.path().app_log_dir().ok()) else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            "the app is not running yet",
        )
            .into_response();
    };
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |since| since.as_secs_f64());
    let path: PathBuf = folder.join("page.log");
    let _one_at_a_time = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
    match append(&path, &entry.line(seconds)) {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("{}: {error}", path.display()),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entry_needs_a_known_kind_and_a_message() {
        let entry = Entry::parse(&json!({"kind": "error", "message": "x is undefined"}));
        assert_eq!(
            entry,
            Ok(Entry {
                kind: "error".into(),
                message: "x is undefined".into(),
                detail: String::new()
            })
        );
        for bad in [
            json!({"message": "m"}),
            json!({"kind": "debug", "message": "m"}),
            json!({"kind": "stall"}),
        ] {
            assert!(Entry::parse(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn long_texts_are_cut() {
        let long = "a".repeat(MAX_TEXT + 10);
        let entry = Entry::parse(&json!({"kind": "error", "message": long, "detail": long}));
        assert!(entry.is_ok_and(|e| e.message.len() == MAX_TEXT && e.detail.len() == MAX_TEXT));
    }

    #[test]
    fn lines_append_and_a_full_log_moves_aside() -> std::io::Result<()> {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("logs").join("page.log");
        append(&path, "one")?;
        append(&path, "two")?;
        assert_eq!(std::fs::read_to_string(&path)?, "one\ntwo\n");
        std::fs::write(
            &path,
            vec![b'x'; usize::try_from(KEEP_BYTES).unwrap_or(0) + 1],
        )?;
        append(&path, "three")?;
        assert_eq!(std::fs::read_to_string(&path)?, "three\n");
        assert!(path.with_extension("log.1").is_file());
        Ok(())
    }

    #[test]
    fn a_line_is_one_json_object() {
        let entry = Entry {
            kind: "stall".into(),
            message: "the page did not run for 3.2 s".into(),
            detail: "presenting".into(),
        };
        let line: Value = serde_json::from_str(&entry.line(12.5)).unwrap_or_default();
        assert_eq!(line["t"], 12.5);
        assert_eq!(line["kind"], "stall");
        assert_eq!(line["detail"], "presenting");
    }
}
