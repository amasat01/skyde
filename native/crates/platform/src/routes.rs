//! The platform's HTTP routes: the plugin listing, the trust grants, a plugin's page files, the
//! generic call to its service and the page's answers to the host's requests.
//!
//! The server's guard already checks the token, the Host and any Origin on `/api/...` and on
//! `/plugins/<id>/api/...`; a route with side effects on this Mac also requires an Origin
//! header, which a browser always sends on a POST.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::DefaultBodyLimit;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Json, Response};
use axum::routing::{get, post};
use axum::{Extension, Router};
use base64::Engine;
use serde_json::{Map, Value, json};
use skyde_core::Host;

use crate::Platform;
use crate::pyrepr::repr;
use crate::service::Context;
use crate::trust::folder_digest;

/// The largest request body a platform route takes: decks with pasted data are large.
const MAX_BODY: usize = 64 * 1024 * 1024;

/// A refusal: a status and its plain-text reason.
type Refusal = (StatusCode, String);

/// All the platform's routes, each reading the platform's state from an extension.
pub(crate) fn routes(platform: Arc<Platform>) -> Router<Arc<Host>> {
    Router::new()
        .route("/api/plugins", get(listing))
        .route("/api/plugins/trust", post(grant_trust))
        .route("/api/private-sites", post(grant_private_site))
        .route("/plugins/{id}/page/{*path}", get(page_file))
        // a GET without a tail has no route: the router answers 405 with `Allow: POST`
        .route("/plugins/{id}/api/{method}/{*tail}", get(call_by_get))
        .route("/plugins/{id}/api/{method}", post(call_by_post))
        .route("/mcp", post(crate::mcp::endpoint))
        .route("/api/page-request/{id}", post(page_answered))
        .route("/api/page-request/{id}/failed", post(page_failed))
        .layer(DefaultBodyLimit::max(MAX_BODY))
        .layer(Extension(platform))
}

/// `GET /api/plugins`: the valid manifests and the skipped folders.
async fn listing(Extension(platform): Extension<Arc<Platform>>) -> Json<Value> {
    Json(platform.plugins.listing())
}

/// `GET /plugins/<id>/page/<file>`: a file of a loaded plugin's `page/` folder, and nothing
/// that lies outside it (a path that leaves `page/`, a link included, is 404).
async fn page_file(
    Extension(platform): Extension<Arc<Platform>>,
    Path((id, file)): Path<(String, String)>,
) -> Result<Response, Refusal> {
    let plugin = platform
        .plugins
        .get(&id)
        .ok_or_else(|| (StatusCode::NOT_FOUND, "no such plugin".to_owned()))?;
    let missing = || (StatusCode::NOT_FOUND, "no such plugin page file".to_owned());
    let root = tokio::fs::canonicalize(plugin.folder.join("page"))
        .await
        .map_err(|_| missing())?;
    let full = tokio::fs::canonicalize(root.join(&file))
        .await
        .map_err(|_| missing())?;
    if !full.starts_with(&root) {
        return Err(missing());
    }
    let bytes = tokio::fs::read(&full).await.map_err(|_| missing())?;
    let kind = mime_guess::from_path(&full).first_or_octet_stream();
    Ok(([(header::CONTENT_TYPE, kind.to_string())], bytes).into_response())
}

/// The Origin rule of a route with side effects on this Mac.
fn need_origin(headers: &HeaderMap) -> Result<(), Refusal> {
    if headers.contains_key(header::ORIGIN) {
        Ok(())
    } else {
        Err((StatusCode::FORBIDDEN, "origin required".to_owned()))
    }
}

/// The body of a request as a JSON value.
fn json_body(body: &Bytes) -> Result<Value, Refusal> {
    serde_json::from_slice(body).map_err(|error| {
        (
            StatusCode::BAD_REQUEST,
            format!("the body is not JSON: {error}"),
        )
    })
}

/// `GET /plugins/<id>/api/<method>/<tail>?<query>`: a call whose params are the query, with
/// the tail as `path`, so a file served this way resolves relative URLs beside it.
async fn call_by_get(
    State(host): State<Arc<Host>>,
    Extension(platform): Extension<Arc<Platform>>,
    Path((id, method, tail)): Path<(String, String, String)>,
    Query(query): Query<Vec<(String, String)>>,
) -> Result<Response, Refusal> {
    let mut params: Map<String, Value> = query
        .into_iter()
        .filter(|(key, _)| key != "token")
        .map(|(key, value)| (key, Value::String(value)))
        .collect();
    params.insert("path".into(), tail.into());
    call(
        Context { host, platform },
        &id,
        &method,
        Value::Object(params),
    )
    .await
}

/// `POST /plugins/<id>/api/<method> {json}`: a call whose params are the body.
async fn call_by_post(
    State(host): State<Arc<Host>>,
    Extension(platform): Extension<Arc<Platform>>,
    Path((id, method)): Path<(String, String)>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, Refusal> {
    if platform.plugins.get(&id).is_none() {
        return Err((StatusCode::NOT_FOUND, "no such plugin".to_owned()));
    }
    need_origin(&headers)?;
    call(Context { host, platform }, &id, &method, json_body(&body)?).await
}

/// Forward a call to the plugin's service and shape its answer: the result as JSON, a result
/// of exactly `{bytes: <base64>, type: <mime>}` as that body, a refusal as `{error}` with the
/// service's status (502 when it gave none).
async fn call(ctx: Context, id: &str, method: &str, params: Value) -> Result<Response, Refusal> {
    if ctx.platform.plugins.get(id).is_none() {
        return Err((StatusCode::NOT_FOUND, "no such plugin".to_owned()));
    }
    let outcome = ctx
        .platform
        .services
        .call(&ctx, id, &format!("{id}/{method}"), params)
        .await;
    let result = match outcome {
        Ok(result) => result,
        Err(failure) => {
            let status = failure
                .status
                .and_then(|code| StatusCode::from_u16(code).ok())
                .unwrap_or(StatusCode::BAD_GATEWAY);
            return Ok((status, Json(json!({"error": failure.message}))).into_response());
        }
    };
    if let Some(body) = bytes_result(&result) {
        return body;
    }
    Ok(Json(result).into_response())
}

/// The body of a `{bytes, type}` result (and only of a result with exactly those two members).
fn bytes_result(result: &Value) -> Option<Result<Response, Refusal>> {
    let members = result.as_object().filter(|members| members.len() == 2)?;
    let (data, kind) = (
        members.get("bytes")?.as_str()?,
        members.get("type")?.as_str()?,
    );
    let decoded = base64::engine::general_purpose::STANDARD.decode(data);
    Some(match decoded {
        Ok(bytes) => Ok(([(header::CONTENT_TYPE, kind.to_owned())], bytes).into_response()),
        Err(error) => Err((
            StatusCode::BAD_GATEWAY,
            format!("the service's bytes are not base64: {error}"),
        )),
    })
}

/// `POST /api/plugins/trust {plugin}`: the user trusts a plugin's service folder as it is now,
/// for the open workspace; it also lets a service placed on the target run on the connected host.
async fn grant_trust(
    State(host): State<Arc<Host>>,
    Extension(platform): Extension<Arc<Platform>>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<Value>, Refusal> {
    need_origin(&headers)?;
    let (root, document) = {
        let opened = host
            .opened
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (opened.root.clone(), opened.document.clone())
    };
    if document.is_none() {
        return Err((StatusCode::CONFLICT, "no document is open".to_owned()));
    }
    let requested = json_body(&body)?["plugin"].clone();
    let plugin = requested
        .as_str()
        .and_then(|id| platform.plugins.get(id))
        .filter(|plugin| plugin.has_service())
        .ok_or_else(|| {
            (
                StatusCode::BAD_REQUEST,
                format!("plugin {} has no service half", repr(&requested)),
            )
        })?;
    let service = plugin.folder.join("service");
    let digest = tokio::task::spawn_blocking(move || folder_digest(&service))
        .await
        .map_err(internal)?
        .map_err(internal)?;
    let workspace = root
        .map(|root| root.to_string_lossy().into_owned())
        .unwrap_or_default();
    platform
        .trust
        .grant(&workspace, &plugin.trust_name(), "", &digest)
        .map_err(internal)?;
    Ok(Json(json!({"ok": true})))
}

/// `POST /api/private-sites {host}`: the user allowed the site host `host` on their private
/// network (the app's own dialog asked); remembered, so that host's sites are read from the
/// private ranges from now on.
async fn grant_private_site(
    Extension(platform): Extension<Arc<Platform>>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<Value>, Refusal> {
    need_origin(&headers)?;
    let requested = json_body(&body)?["host"].clone();
    let host = requested.as_str().unwrap_or_default();
    platform.private_sites.grant(host).map_err(|error| {
        let status = match error.kind() {
            std::io::ErrorKind::InvalidInput => StatusCode::BAD_REQUEST,
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        };
        (status, error.to_string())
    })?;
    Ok(Json(json!({"ok": true})))
}

fn internal(error: impl std::fmt::Display) -> Refusal {
    (StatusCode::INTERNAL_SERVER_ERROR, error.to_string())
}

/// The refusal for an id that no request waits under.
fn not_waiting() -> Refusal {
    (
        StatusCode::NOT_FOUND,
        "no page request with that id is waiting".to_owned(),
    )
}

/// `POST /api/page-request/<id> {result}`: the page's answer; the request ends with it.
async fn page_answered(
    Extension(platform): Extension<Arc<Platform>>,
    Path(id): Path<String>,
    body: Bytes,
) -> Result<Json<Value>, Refusal> {
    let result = json_body(&body)?["result"].clone();
    if platform.requests.finish(&id, result) {
        Ok(Json(json!({"ok": true})))
    } else {
        Err(not_waiting())
    }
}

/// `POST /api/page-request/<id>/failed {message}`: the page could not answer; the request ends
/// with its message.
async fn page_failed(
    Extension(platform): Extension<Arc<Platform>>,
    Path(id): Path<String>,
    body: Bytes,
) -> Result<Json<Value>, Refusal> {
    let message = json_body(&body)?["message"]
        .as_str()
        .filter(|message| !message.is_empty())
        .unwrap_or("?")
        .to_owned();
    if platform.requests.fail(&id, message) {
        Ok(Json(json!({"ok": true})))
    } else {
        Err(not_waiting())
    }
}
