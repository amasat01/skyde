//! The routes of the presentation workspace: make, open or export one, open documents, and its
//! versions (git commits).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::{Path as UrlPath, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde_json::{Value, json};
use skyde_core::Host;
use skyde_core::error::Error;
use tokio_util::io::ReaderStream;

use crate::bundle::{EXTENSION, export_bundle, open_bundle};
use crate::layout::create_workspace;
use crate::local::{normalize, real_path};
use crate::make::{Plan, ask, make_workspace};
use crate::mirror;
use crate::scratch::Scratch;
use crate::state::{self, Files};
use crate::workspace::{Workspace, is_inside, is_workspace_folder};

/// The longest version name kept.
const MAX_VERSION_NAME: usize = 100;
/// The name of the version the page makes before presenting.
const AUTO_NAME: &str = "Automatic version before presenting";
/// The largest request body read (the routes take small JSON documents).
const BODY_LIMIT: usize = 1 << 20;

/// A refused request, ready to send. A refused workspace operation or an unreachable host is a
/// 409 (`From<Error>`).
struct Reject(Box<Response>);

impl From<Error> for Reject {
    fn from(error: Error) -> Self {
        Self(Box::new(say(StatusCode::CONFLICT, error.to_string())))
    }
}

type Reply = Result<Response, Reject>;

fn say(status: StatusCode, text: impl Into<String>) -> Response {
    (status, text.into()).into_response()
}

fn reject(status: StatusCode, text: impl Into<String>) -> Reject {
    Reject(Box::new(say(status, text)))
}

fn json_reply(value: &Value) -> Response {
    axum::Json(value).into_response()
}

fn finish(reply: Reply) -> Response {
    reply.unwrap_or_else(|Reject(response)| *response)
}

/// The JSON object a request carries (an empty body is `{}`).
async fn body_object(body: Body) -> Result<Value, Reject> {
    let bytes = axum::body::to_bytes(body, BODY_LIMIT)
        .await
        .map_err(|e| reject(StatusCode::BAD_REQUEST, e.to_string()))?;
    if bytes.is_empty() {
        return Ok(json!({}));
    }
    match serde_json::from_slice::<Value>(&bytes) {
        Ok(value @ Value::Object(_)) => Ok(value),
        _ => Err(reject(StatusCode::BAD_REQUEST, "the body is a JSON object")),
    }
}

/// The text fields `keys` of a request body, as paths on this Mac. The page's Origin is
/// required: a browser always sends one on a POST, so a request without is not the page.
async fn paths_of(
    headers: &HeaderMap,
    body: Body,
    keys: &[&str],
) -> Result<(Vec<String>, Value), Reject> {
    if !headers.contains_key(header::ORIGIN) {
        return Err(reject(StatusCode::FORBIDDEN, "origin required"));
    }
    let object = body_object(body).await?;
    let paths: Vec<String> = keys
        .iter()
        .filter_map(|key| object[*key].as_str().map(|p| p.trim().to_owned()))
        .filter(|p| !p.is_empty())
        .collect();
    if paths.len() != keys.len() {
        return Err(reject(
            StatusCode::BAD_REQUEST,
            format!("expected {{{}}}: paths on this Mac", keys.join(", ")),
        ));
    }
    Ok((paths, object))
}

/// The open workspace, or a 409 saying `reason` for a plain deck.
fn need_workspace(files: &Files, reason: &str) -> Result<Arc<Workspace>, Reject> {
    files
        .workspace()
        .ok_or_else(|| reject(StatusCode::CONFLICT, reason))
}

fn need_versions(files: &Files) -> Result<Arc<Workspace>, Reject> {
    need_workspace(files, "versions need a workspace: this is a plain deck")
}

/// Open `workspace`: a connected remote kernel's host gets its mirror first, and the kernel and
/// the plugin services are told. All or nothing: what is open changes only after the mirror is up.
async fn switch_to(
    files: &Files,
    host: &Arc<Host>,
    workspace: Workspace,
) -> Result<Arc<Workspace>, Error> {
    if let Some(old) = &workspace.left_old_folder {
        host.emit(&json!({
            "ev": "error", "op": null,
            "msg": format!(
                "{} is left over from an earlier release; the workspace uses .skyde and the old \
                 folder can be deleted",
                old.display()
            ),
        }));
    }
    let workspace = Arc::new(workspace);
    let live = host
        .connection
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    let mirror = match &live {
        Some(connection) => mirror::bring_up(host, &workspace, connection).await?,
        None => None,
    };
    // the watch baselines belong to the folder this replaces
    files
        .watches
        .stop(skyde_core::protocol::Root::Workspace)
        .await;
    files.set_mirror(mirror).await;
    files.set_workspace(host, Some(Arc::clone(&workspace)));
    host.opened_changed().await;
    Ok(workspace)
}

fn opened_reply(workspace: &Workspace) -> Response {
    json_reply(&json!({"ok": true, "open": workspace.open()}))
}

/// `POST /api/workspace {path}`: create a workspace in a new or empty folder and open it.
async fn create(files: Arc<Files>, host: Arc<Host>, request: Request) -> Reply {
    let (headers, body) = (request.headers().clone(), request.into_body());
    let (paths, _) = paths_of(&headers, body, &["path"]).await?;
    let workspace = switch_to(&files, &host, create_workspace(&paths[0]).await?).await?;
    Ok(opened_reply(&workspace))
}

/// `POST /api/workspace/open {path}`: open the workspace in that folder.
async fn open_workspace(files: Arc<Files>, host: Arc<Host>, request: Request) -> Reply {
    let (headers, body) = (request.headers().clone(), request.into_body());
    let (paths, _) = paths_of(&headers, body, &["path"]).await?;
    let workspace = switch_to(&files, &host, Workspace::load(&paths[0])?).await?;
    Ok(opened_reply(&workspace))
}

/// `POST /api/workspace/from-deck {path}`: make a workspace from the open plain deck. The deck,
/// what it references, its sidecars and its snapshots (as the first versions) are copied into the
/// new folder; the original stays, recorded as moved. The workspace opens, and the original
/// deck's template trust applies to the copy.
async fn from_deck(files: Arc<Files>, host: Arc<Host>, request: Request) -> Reply {
    let (headers, body) = (request.headers().clone(), request.into_body());
    let (paths, _) = paths_of(&headers, body, &["path"]).await?;
    if files.workspace().is_some() {
        return Err(reject(
            StatusCode::CONFLICT,
            "this deck is already in a workspace",
        ));
    }
    let original = state::opened(&host)
        .document
        .ok_or_else(|| reject(StatusCode::CONFLICT, "no document is open"))?;
    let plan = Plan::of(&host, &original).await?;
    let workspace = make_workspace(&paths[0], &original, &plan).await?;
    let copy = workspace
        .open()
        .first()
        .map(|first| workspace.path(first))
        .unwrap_or_default();
    ask(
        &host,
        &original,
        "carry_trust",
        json!({"to": copy.to_string_lossy()}),
    )
    .await?;
    files.moved.record(&original, &workspace.folder)?;
    let workspace = switch_to(&files, &host, workspace).await?;
    Ok(opened_reply(&workspace))
}

/// `POST /api/workspace/from-bundle {bundle, path}`: open a bundle as a NEW workspace; `bundle`
/// is the file on this Mac, `path` the new or empty folder it is made in.
async fn from_bundle(files: Arc<Files>, host: Arc<Host>, request: Request) -> Reply {
    let (headers, body) = (request.headers().clone(), request.into_body());
    let (paths, _) = paths_of(&headers, body, &["bundle", "path"]).await?;
    let made = open_bundle(&host.config, &paths[0], &paths[1]).await?;
    let workspace =
        Arc::try_unwrap(made).map_err(|_| Error::refused("the new workspace is still in use"))?;
    let workspace = switch_to(&files, &host, workspace).await?;
    Ok(opened_reply(&workspace))
}

/// A file name for `stem`: anything but letters, digits, `_`, `.`, `-` and space becomes `_`.
fn safe_name(stem: &str) -> String {
    let name: String = stem
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || "_.- ".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    if name.is_empty() {
        "workspace".into()
    } else {
        name
    }
}

/// `POST /api/workspace/export`: the open workspace as a `.skydebundle` attachment.
async fn export(files: Arc<Files>, host: Arc<Host>, _request: Request) -> Reply {
    let workspace = need_workspace(&files, "only a workspace can be exported as a bundle")?;
    let stem = workspace.open().first().map_or_else(
        || workspace.folder.to_string_lossy().into_owned(),
        |first| first.trim_end_matches(".md").to_owned(),
    );
    let base = Path::new(&stem)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let name = safe_name(&base);
    let scratch = Scratch::new(&host.config).map_err(Error::from)?;
    scratch.create().map_err(Error::from)?;
    let path = scratch.0.join(format!("{name}{EXTENSION}"));
    export_bundle(&host, &workspace, &path).await?;
    let file = tokio::fs::File::open(&path).await.map_err(Error::from)?;
    let length = file.metadata().await.map_err(Error::from)?.len();
    drop(scratch); // the open file stays readable; nothing is left on disk
    let mut response = Response::new(Body::from_stream(ReaderStream::with_capacity(
        file,
        1 << 20,
    )));
    let out = response.headers_mut();
    out.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/zip"),
    );
    out.insert(header::CONTENT_LENGTH, HeaderValue::from(length));
    if let Ok(value) = HeaderValue::from_str(&format!("attachment; filename=\"{name}{EXTENSION}\""))
    {
        out.insert(header::CONTENT_DISPOSITION, value);
    }
    Ok(response)
}

/// `GET /api/open`: `{open, workspace, moved}`. `open` lists the documents to open
/// (folder-relative): the workspace's, or the plain deck the host started with; empty when none.
async fn open_documents(files: Arc<Files>, host: Arc<Host>, _request: Request) -> Reply {
    let open = files.open_documents(&host);
    if let Some(workspace) = files.workspace() {
        return Ok(json_reply(
            &json!({"open": open, "workspace": workspace.public(), "moved": null}),
        ));
    }
    let opened = state::opened(&host);
    let moved = open
        .first()
        .zip(opened.root.as_deref())
        .and_then(|(first, root)| files.moved.moved_to(&root.join(first)));
    Ok(json_reply(
        &json!({"open": open, "workspace": null, "moved": moved}),
    ))
}

/// What a `POST /api/open` asks for, once checked: the file, and where it lies.
struct Document {
    full: PathBuf,
    /// The path relative to the file root when the name as typed lies inside it.
    inside: Option<PathBuf>,
}

/// Find the file `path` names, refusing a link that leads out of the file root and a missing file.
fn locate(root: Option<&Path>, path: &str) -> Result<Document, Reject> {
    if root.is_none() && !Path::new(path).is_absolute() {
        return Err(reject(
            StatusCode::BAD_REQUEST,
            format!("{path}: no folder is open, give an absolute path"),
        ));
    }
    let joined = root.unwrap_or_else(|| Path::new("")).join(path);
    let full = real_path(&joined);
    // as typed, links not followed
    let named_inside = root.is_some_and(|r| normalize(&joined).starts_with(r));
    if named_inside && root.is_some_and(|r| !is_inside(r, &full)) {
        return Err(reject(
            StatusCode::CONFLICT,
            format!("{path}: a link leads out of the folder"),
        ));
    }
    if !full.is_file() {
        return Err(reject(
            StatusCode::NOT_FOUND,
            format!("{path}: no such file"),
        ));
    }
    let inside = named_inside
        .then(|| root.and_then(|r| full.strip_prefix(real_path(r)).ok().map(Path::to_path_buf)))
        .flatten();
    Ok(Document { full, inside })
}

/// Write `text` to the file `path` names before it is opened: the first save of a document that
/// had no file. The user chose the place in a save panel, which already asked before replacing a
/// file, so an existing file is overwritten. A workspace takes files inside its folder only; the
/// folder the file goes into must exist.
async fn write_first(
    root: Option<&Path>,
    in_workspace: bool,
    path: &str,
    text: &Value,
) -> Result<(), Reject> {
    let text = text
        .as_str()
        .ok_or_else(|| reject(StatusCode::BAD_REQUEST, "`text` is the file's text"))?;
    let full = match root {
        Some(root) => root.join(path),
        None if Path::new(path).is_absolute() => PathBuf::from(path),
        None => {
            return Err(reject(
                StatusCode::BAD_REQUEST,
                format!("{path}: no folder is open, give an absolute path"),
            ));
        }
    };
    if in_workspace && root.is_some_and(|r| !is_inside(r, &full)) {
        return Err(reject(
            StatusCode::CONFLICT,
            format!("{path}: outside the workspace folder; save it inside the workspace"),
        ));
    }
    if !full.parent().is_some_and(Path::is_dir) {
        return Err(reject(
            StatusCode::NOT_FOUND,
            format!("{path}: no such folder"),
        ));
    }
    tokio::fs::write(&full, text).await.map_err(|error| {
        reject(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("{path}: could not be written: {error}"),
        )
    })
}

/// `POST /api/open {path, as?, text?}`: make a document the first open one. `as` names the file
/// kind it opens as, `<plugin>.<kind>`; `text` writes the file first (see `write_first`). Inside
/// the root it joins the open documents (a workspace keeps it in its manifest). Outside it, a
/// start without a workspace becomes a plain start in the file's folder; a workspace refuses by
/// name. The kernel stays; plugin services restart when the root changes.
async fn open_document(files: Arc<Files>, host: Arc<Host>, request: Request) -> Reply {
    let (headers, body) = (request.headers().clone(), request.into_body());
    let (paths, object) = paths_of(&headers, body, &["path"]).await?;
    let path = &paths[0];
    let root = state::opened(&host).root;
    let named = match &object["as"] {
        Value::Null => None,
        Value::String(kind) => Some(kind.as_str()),
        _ => {
            return Err(reject(
                StatusCode::BAD_REQUEST,
                "`as` is a file kind, `<plugin>.<kind>`",
            ));
        }
    };
    let plugins = host.plugins.get().ok_or_else(|| {
        reject(
            StatusCode::CONFLICT,
            "no plugins are available to open documents",
        )
    })?;
    if !object["text"].is_null() {
        // the kind goes by the file's name, so it is checked before anything is written
        plugins.check_open(path, named)?;
        let in_workspace = files.workspace().is_some();
        write_first(root.as_deref(), in_workspace, path, &object["text"]).await?;
    }
    let document = locate(root.as_deref(), path)?;
    plugins.check_open(&document.full.to_string_lossy(), named)?;
    match (document.inside, files.workspace()) {
        (Some(relative), Some(workspace)) => {
            let relative = relative.to_string_lossy().into_owned();
            let change = async {
                workspace.change_manifest(|m| {
                    let others = m["open"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|p| p.as_str() != Some(&relative))
                        .cloned();
                    m["open"] =
                        Value::Array(std::iter::once(json!(relative)).chain(others).collect());
                })
            };
            files.saving(&host, change).await?;
            files.set_workspace(&host, Some(workspace));
        }
        (Some(relative), None) => {
            let root = root.unwrap_or_default();
            state::set_document(&host, &root.join(relative));
        }
        (None, Some(_)) => {
            return Err(reject(
                StatusCode::CONFLICT,
                format!("{path}: outside the workspace folder; open another workspace instead"),
            ));
        }
        (None, None) => {
            files.open_plain(&host, &document.full);
            host.opened_changed().await;
        }
    }
    Ok(json_reply(
        &json!({"ok": true, "open": files.open_documents(&host)}),
    ))
}

/// The first deck of `folder`: the `.md` file whose name sorts first, hidden files left out.
fn first_deck(folder: &Path) -> std::io::Result<Option<PathBuf>> {
    let mut decks: Vec<PathBuf> = std::fs::read_dir(folder)?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_file()
                && path.extension().is_some_and(|ext| ext == "md")
                && !path
                    .file_name()
                    .is_some_and(|name| name.to_string_lossy().starts_with('.'))
        })
        .collect();
    decks.sort();
    Ok(decks.into_iter().next())
}

/// `POST /api/open/folder {path}`: open a folder the user picked. A workspace folder opens as a
/// workspace; any other folder becomes the plain file root and opens its first deck (the `.md`
/// file sorting first), or none when it holds no deck. Answers `{ok, open, workspace}`; 404 for
/// a path that is no folder.
async fn open_folder(files: Arc<Files>, host: Arc<Host>, request: Request) -> Reply {
    let (headers, body) = (request.headers().clone(), request.into_body());
    let (paths, _) = paths_of(&headers, body, &["path"]).await?;
    let folder = real_path(&normalize(Path::new(&paths[0])));
    if !folder.is_dir() {
        return Err(reject(
            StatusCode::NOT_FOUND,
            format!("{}: no such folder", paths[0]),
        ));
    }
    if is_workspace_folder(&folder) {
        let workspace = switch_to(&files, &host, Workspace::load(&paths[0])?).await?;
        return Ok(json_reply(
            &json!({"ok": true, "open": workspace.open(), "workspace": true}),
        ));
    }
    let deck = first_deck(&folder).map_err(Error::from)?;
    // the watch baselines and a mirror belong to the workspace this replaces
    files
        .watches
        .stop(skyde_core::protocol::Root::Workspace)
        .await;
    files.set_mirror(None).await;
    files.open_plain_folder(&host, Some(&folder), deck);
    host.opened_changed().await;
    Ok(json_reply(
        &json!({"ok": true, "open": files.open_documents(&host), "workspace": false}),
    ))
}

/// `GET /api/versions`: `{versions: [{id, ts, name}], dirty}`, newest first.
async fn list_versions(files: Arc<Files>, _host: Arc<Host>, _request: Request) -> Reply {
    let workspace = need_versions(&files)?;
    Ok(json_reply(
        &json!({"versions": workspace.versions().await?, "dirty": workspace.dirty().await?}),
    ))
}

/// This Mac's local time as `YYYY-MM-DD HH:MM`, the name of a version the page did not name.
async fn local_time_name() -> String {
    let out = tokio::process::Command::new("date")
        .arg("+%Y-%m-%d %H:%M")
        .output()
        .await;
    out.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .unwrap_or_default()
}

/// `POST /api/versions {name?, auto?}`: commit the workspace as a version. `auto` marks the
/// version the page makes before presenting. The reply's `id` is null when nothing had changed.
async fn save_version(files: Arc<Files>, _host: Arc<Host>, request: Request) -> Reply {
    let workspace = need_versions(&files)?;
    let body = body_object(request.into_body()).await?;
    let given = body["name"]
        .as_str()
        .unwrap_or_default()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let name = if body["auto"].as_bool().unwrap_or(false) {
        AUTO_NAME.to_owned()
    } else {
        given
    };
    let name: String = name.chars().take(MAX_VERSION_NAME).collect();
    let name = if name.is_empty() {
        local_time_name().await
    } else {
        name
    };
    Ok(json_reply(
        &json!({"ok": true, "id": workspace.save_version(&name).await?}),
    ))
}

/// `GET /api/versions/<id>`: `{text}`, the deck as it was in that version (read-only).
async fn read_version(files: Arc<Files>, id: String) -> Reply {
    let workspace = need_versions(&files)?;
    Ok(json_reply(
        &json!({"text": workspace.read_version(&id).await?}),
    ))
}

/// `POST /api/versions/<id>/restore`: make the workspace equal to that version. A dirty tree is
/// saved as a version first, then the restore is a new version. The reply's `id` is null when
/// the workspace already equalled that version.
async fn restore_version(files: Arc<Files>, host: Arc<Host>, id: String) -> Reply {
    let workspace = need_versions(&files)?;
    let restored = files.saving(&host, workspace.restore(&id)).await?;
    Ok(json_reply(&json!({"ok": true, "id": restored})))
}

/// Mount `handler` with the part's state: it receives the files state, the host and the request.
macro_rules! mount {
    ($files:expr, $handler:path) => {{
        let files = Arc::clone($files);
        move |State(host): State<Arc<Host>>, request: Request| {
            let files = Arc::clone(&files);
            async move { finish($handler(files, host, request).await) }
        }
    }};
}

/// The routes of this area.
pub fn routes(files: &Arc<Files>) -> Router<Arc<Host>> {
    let (read, restore) = (Arc::clone(files), Arc::clone(files));
    Router::new()
        .route(
            "/api/open",
            get(mount!(files, open_documents)).post(mount!(files, open_document)),
        )
        .route("/api/open/folder", post(mount!(files, open_folder)))
        .route("/api/workspace", post(mount!(files, create)))
        .route("/api/workspace/from-deck", post(mount!(files, from_deck)))
        .route("/api/workspace/export", post(mount!(files, export)))
        .route(
            "/api/workspace/from-bundle",
            post(mount!(files, from_bundle)),
        )
        .route("/api/workspace/open", post(mount!(files, open_workspace)))
        .route(
            "/api/versions",
            get(mount!(files, list_versions)).post(mount!(files, save_version)),
        )
        .route(
            "/api/versions/{id}",
            get(move |UrlPath(id): UrlPath<String>| {
                let files = Arc::clone(&read);
                async move { finish(read_version(files, id).await) }
            }),
        )
        .route(
            "/api/versions/{id}/restore",
            post(
                move |State(host): State<Arc<Host>>, UrlPath(id): UrlPath<String>| {
                    let files = Arc::clone(&restore);
                    async move { finish(restore_version(files, host, id).await) }
                },
            ),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bundle_file_name_keeps_letters_digits_and_a_few_marks() {
        assert_eq!(safe_name("My talk-1.v2"), "My talk-1.v2");
        assert_eq!(safe_name("a/b:c"), "a_b_c");
        assert_eq!(safe_name(""), "workspace");
    }
}
