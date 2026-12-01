//! The requests a plugin's service sends to the host (`host/...`): asking the editor page,
//! the trust list and file trees that template trust is decided on, and the private-network hosts
//! the user allowed.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine;
use serde_json::{Map, Value, json};

use skyde_core::protocol::Target;
use skyde_core::shared::PrivateSites as _;
use skyde_core::shell::quote;

use crate::plugins::Plugin;
use crate::service::{Context, ServiceError, State, reply, workspace_of};
use crate::tree::{TRUST_TREE_SKIP, realpath, tree_files, tree_hash};

/// JSON-RPC: the method does not exist.
const NOT_FOUND: i64 = -32601;
/// JSON-RPC: the host's handler failed; the message says why.
const FAILED: i64 = -32000;
/// Seconds the page gets to answer a service's request when the manifest names none for its kind.
const PAGE_TIMEOUT: Duration = Duration::from_secs(30);

/// Answer one request of a service with its handler's result or error.
pub(crate) async fn serve(state: Arc<Mutex<State>>, ctx: Context, plugin: Plugin, message: Value) {
    let method = message["method"].as_str().unwrap_or_default().to_owned();
    let params = message
        .get("params")
        .filter(|params| params.is_object())
        .cloned();
    let params = params.unwrap_or_else(|| json!({}));
    let mut answer = json!({"jsonrpc": "2.0", "id": message["id"]});
    match handle(&ctx, &plugin, &method, &params).await {
        None => {
            answer["error"] =
                json!({"code": NOT_FOUND, "message": format!("unknown method {method}")});
        }
        Some(Ok(result)) => answer["result"] = result,
        Some(Err(error)) => {
            answer["error"] = json!({"code": FAILED, "message": error.message});
            if let Some(status) = error.status {
                answer["error"]["data"] = json!({"status": status});
            }
        }
    }
    reply(&state, &plugin.id, &answer).await;
}

/// The handler of `method`; none when the host has no such request.
async fn handle(
    ctx: &Context,
    plugin: &Plugin,
    method: &str,
    params: &Value,
) -> Option<Result<Value, ServiceError>> {
    Some(match method {
        "host/write_file" => write_file(ctx, params).await,
        "host/page_request" => page_request(ctx, plugin, params).await,
        "host/trust_check" => trust(ctx, params, false).await,
        "host/trust_grant" => trust(ctx, params, true).await,
        "host/private_sites" => Ok(private_sites(ctx)),
        "host/tree_files" => tree_listing(params).await,
        "host/pythons" => Ok(pythons(ctx)),
        "host/run_local" => run_local(ctx, params).await,
        "host/share_start" | "host/share_feed" | "host/share_revoke" | "host/share_stop" => {
            share(ctx, plugin, method, params).await
        }
        _ => return None,
    })
}

fn text<'a>(params: &'a Value, key: &str) -> &'a str {
    params[key].as_str().unwrap_or_default()
}

/// `host/write_file {path, text | bytes, base}`: write a workspace file as a page's save does;
/// `bytes` is base64 and `base` the hash the service read the file at (null: it must not
/// exist). The files part owns the write; a changed file refuses it.
async fn write_file(ctx: &Context, params: &Value) -> Result<Value, ServiceError> {
    let data = match params["bytes"].as_str() {
        Some(encoded) => base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .map_err(|error| ServiceError::new(format!("bytes are not base64: {error}")))?,
        None => text(params, "text").as_bytes().to_vec(),
    };
    let base = params["base"].as_str().map(str::to_owned);
    let Some(workspace) = ctx.host.workspace.get() else {
        return Err(ServiceError::new("no document is open"));
    };
    let hash = workspace
        .write_file(text(params, "path"), data, base)
        .await
        .map_err(|error| {
            let changed = matches!(error, skyde_core::Error::Changed(_));
            ServiceError {
                status: changed.then_some(409), // the service retries a name that was taken
                ..ServiceError::new(error.to_string())
            }
        })?;
    Ok(json!({"hash": hash}))
}

/// `host/share_start {mode}`, `host/share_feed {payload}`, `host/share_revoke {role}` and
/// `host/share_stop {}`: the plugin starts, feeds, revokes and stops the share; `{}` when done.
async fn share(
    ctx: &Context,
    plugin: &Plugin,
    method: &str,
    params: &Value,
) -> Result<Value, ServiceError> {
    let Some(sharing) = ctx.host.sharing.get() else {
        return Err(ServiceError::new("sharing is not available in this host"));
    };
    let done = match method {
        "host/share_start" => {
            sharing
                .start(&plugin.id, text(params, "mode"), plugin.stylesheets())
                .await
        }
        "host/share_feed" => sharing.feed(params["payload"].clone()),
        "host/share_revoke" => sharing.revoke(text(params, "role")),
        _ => {
            sharing.stop(&plugin.id).await;
            Ok(())
        }
    };
    done.map(|()| json!({}))
        .map_err(|error| ServiceError::new(error.to_string()))
}

/// `host/pythons {}`: `{pythons}`, the interpreters of this Mac a deck may name, sorted.
fn pythons(ctx: &Context) -> Value {
    let allowed = ctx
        .host
        .pythons
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    json!({"pythons": allowed.iter().collect::<Vec<_>>()})
}

/// A refusal with the HTTP status `status` for the page.
fn refused(message: String, status: u16) -> ServiceError {
    ServiceError {
        status: Some(status),
        ..ServiceError::new(message)
    }
}

/// The longest a `host/run_local` command may run, whatever it asks.
const RUN_LOCAL_LIMIT: f64 = 600.0;

/// `host/run_local {python, args, cwd, timeout, env}`: run an interpreter on THIS machine (a
/// Sphinx build of a theme, say) and answer `{code, stdout, stderr}`. `python` is one the host
/// lists in `host/pythons`, or "" for the host's own default (`--python`); any other is refused,
/// so a service never names an arbitrary program. Running out of `timeout` seconds is an error.
async fn run_local(ctx: &Context, params: &Value) -> Result<Value, ServiceError> {
    let asked = text(params, "python");
    let python = if asked.is_empty() {
        ctx.host.config.python.as_str()
    } else {
        asked
    };
    if !asked.is_empty()
        && !ctx
            .host
            .pythons
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains(asked)
    {
        return Err(refused(
            format!("{asked} is not an interpreter the app lists"),
            400,
        ));
    }
    let mut words = vec![quote(python)];
    for arg in params["args"].as_array().into_iter().flatten() {
        words.push(quote(arg.as_str().unwrap_or_default()));
    }
    let mut env = Vec::new();
    for (key, value) in params["env"].as_object().into_iter().flatten() {
        let fits = !key.is_empty() && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
        if !fits {
            return Err(refused(
                format!("{key:?} is not an environment variable name"),
                400,
            ));
        }
        env.push(format!(
            "{key}={}",
            quote(value.as_str().unwrap_or_default())
        ));
    }
    let command = format!(
        "cd {} && exec env {} {}",
        quote(text(params, "cwd")),
        env.join(" "),
        words.join(" ")
    );
    let seconds = params["timeout"]
        .as_f64()
        .unwrap_or(RUN_LOCAL_LIMIT)
        .clamp(1.0, RUN_LOCAL_LIMIT);
    let connector = ctx
        .host
        .connector
        .get()
        .ok_or_else(|| ServiceError::new("no host connections are available"))?;
    let transport = connector
        .open(&Target::default())
        .await
        .map_err(|e| ServiceError::new(e.to_string()))?;
    let ran = transport
        .run(&command, None, Duration::from_secs_f64(seconds))
        .await
        .map_err(|e| ServiceError::new(format!("{python}: {e}")))?;
    Ok(json!({"code": ran.status, "stdout": ran.stdout, "stderr": ran.stderr}))
}

/// `host/page_request {kind, params}`: the newest editor page runs the plugin's handler of
/// `kind`; the answer is what the page returns. The page gets the seconds the manifest's
/// `service.timeouts` names for `page/<kind>`, else 30.
async fn page_request(
    ctx: &Context,
    plugin: &Plugin,
    params: &Value,
) -> Result<Value, ServiceError> {
    let kind = text(params, "kind");
    let mut payload = Map::new();
    payload.insert("plugin".into(), plugin.id.clone().into());
    payload.insert("kind".into(), kind.into());
    payload.insert("params".into(), params["params"].clone());
    let what = format!("answer {} {kind}", plugin.id);
    ctx.platform
        .requests
        .ask(
            &ctx.host,
            "page_request",
            payload,
            page_timeout(plugin, kind),
            &what,
        )
        .await
        .map_err(|error| ServiceError::new(error.to_string()))
}

/// The time the page gets for `plugin`'s page request of `kind`: the manifest's
/// `service.timeouts["page/<kind>"]`, else `PAGE_TIMEOUT`. The plugin knows how long its page
/// work may take (loading a web site, say); the host does not.
fn page_timeout(plugin: &Plugin, kind: &str) -> Duration {
    plugin.manifest["service"]["timeouts"][format!("page/{kind}")]
        .as_f64()
        .map_or(PAGE_TIMEOUT, Duration::from_secs_f64)
}

/// `host/trust_check` and `host/trust_grant {deck, template, python, root}`: whether the user
/// confirmed building the template of `deck` by running code, or remember that they do.
/// `root` is the folder the build runs code from, hashed with the trust skip list ("" for a
/// URL: no tree).
async fn trust(ctx: &Context, params: &Value, grant: bool) -> Result<Value, ServiceError> {
    let workspace = workspace_of(&ctx.host);
    if workspace.is_empty() {
        return Err(ServiceError::new("no document is open"));
    }
    let folder = realpath(Path::new(&workspace));
    let deck = realpath(&folder.join(text(params, "deck")))
        .to_string_lossy()
        .into_owned();
    let root = text(params, "root").to_owned();
    let conf = if root.is_empty() {
        String::new()
    } else {
        tokio::task::spawn_blocking(move || tree_hash(Path::new(&root)))
            .await
            .map_err(|error| ServiceError::new(error.to_string()))?
            .map_err(|error| ServiceError::new(error.to_string()))?
    };
    let (template, python) = (text(params, "template"), text(params, "python"));
    if !grant {
        return Ok(json!({"trusted": ctx.platform.trust.has(&deck, template, python, &conf)}));
    }
    ctx.platform
        .trust
        .grant(&deck, template, python, &conf)
        .map_err(|error| ServiceError::new(error.to_string()))?;
    Ok(json!({}))
}

/// `host/private_sites {}`: `{hosts}`, the site hosts the user allowed on their private network,
/// sorted; a service reads only hosts it asked for from the private ranges when they are listed.
fn private_sites(ctx: &Context) -> Value {
    json!({"hosts": ctx.platform.private_sites.allowed().into_iter().collect::<Vec<_>>()})
}

/// `host/tree_files {root, skip?}`: the relative paths of the files under `root`, never
/// entering the trust skip folders nor the folder names in `skip`.
async fn tree_listing(params: &Value) -> Result<Value, ServiceError> {
    let root = text(params, "root").to_owned();
    let extra: Vec<String> = params["skip"].as_array().map_or_else(Vec::new, |names| {
        names
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect()
    });
    let files = tokio::task::spawn_blocking(move || {
        let skip: Vec<&str> = TRUST_TREE_SKIP
            .iter()
            .copied()
            .chain(extra.iter().map(String::as_str))
            .collect();
        tree_files(Path::new(&root), &skip)
    })
    .await
    .map_err(|error| ServiceError::new(error.to_string()))?;
    Ok(json!({"files": files}))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::Duration;

    use serde_json::json;

    use super::{PAGE_TIMEOUT, page_timeout};
    use crate::plugins::Plugin;

    #[test]
    fn a_page_request_waits_as_long_as_the_manifest_names_for_its_kind_else_the_default() {
        let plugin = Plugin {
            id: "p".into(),
            folder: PathBuf::new(),
            manifest: json!({"service": {"timeouts": {"page/slow": 90, "call": 5}}}),
        };
        assert_eq!(page_timeout(&plugin, "slow"), Duration::from_secs(90));
        // a service method's entry is not a page kind's
        assert_eq!(page_timeout(&plugin, "call"), PAGE_TIMEOUT);
    }
}
