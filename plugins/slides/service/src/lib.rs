//! The slides plugin's service half: deck files and their parts, renders, exports (pptx among
//! them), templates and their trust, and the share feed.
//!
//! Each `slides/...` method of docs/PLUGINS.md keeps the name, parameters and answers it had.

#![allow(
    clippy::case_sensitive_file_extension_comparisons,
    reason = "deck, include and sheet names are matched exactly as the page matches them"
)]

pub mod deckfile;
pub mod deckio;
pub mod decks;
pub mod documents;
pub mod exports;
pub mod markup;
pub mod paths;
pub mod pptx_export;
pub mod pytext;
pub mod references;
pub mod renders;
pub mod sharefeed;
pub mod themes;
pub mod theming;

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use futures::future::BoxFuture;
use serde_json::{Value, json};
use skyde_service::{CONTRACT, Error, Handler, HostLink};

/// What every method is given: the host's workspace folder ("" for a plain deck), the folder
/// built themes are cached in, and the line to the host.
#[derive(Clone)]
pub struct Ctx {
    /// The workspace folder the host gave at `initialize` ("" for none).
    pub workspace: String,
    /// `<state>/themes`, the theme cache ("" before `initialize` named a state folder).
    pub cache: PathBuf,
    /// Requests to the host and notifications.
    pub link: HostLink,
}

/// The slides half: what `initialize` told it.
#[derive(Default)]
pub struct Slides {
    started: Mutex<(String, PathBuf)>,
}

/// The start of the half linked into the app.
pub fn linked(stream: tokio::io::DuplexStream) -> BoxFuture<'static, ()> {
    skyde_service::serve_linked(stream, Arc::new(Slides::default()))
}

impl Slides {
    fn context(&self, link: HostLink) -> Ctx {
        let started = self.started.lock().unwrap_or_else(PoisonError::into_inner);
        Ctx {
            workspace: started.0.clone(),
            cache: started.1.clone(),
            link,
        }
    }
}

impl Handler for Slides {
    fn call(
        &self,
        method: String,
        params: Value,
        link: HostLink,
    ) -> BoxFuture<'static, Result<Value, Error>> {
        if method == "initialize" {
            let state = params["state"].as_str().unwrap_or_default();
            *self.started.lock().unwrap_or_else(PoisonError::into_inner) = (
                params["workspace"].as_str().unwrap_or_default().to_owned(),
                if state.is_empty() {
                    PathBuf::new()
                } else {
                    PathBuf::from(state).join("themes")
                },
            );
            return Box::pin(async {
                Ok(json!({"contract": CONTRACT, "capabilities": ["tools"]}))
            });
        }
        let ctx = self.context(link);
        Box::pin(async move { dispatch(&method, params, ctx).await })
    }
}

/// The result of `method`: every `slides/...` method and `tools/call`. A defect is named with the
/// method it happened in.
async fn dispatch(method: &str, params: Value, ctx: Ctx) -> Result<Value, Error> {
    let answer = match method {
        "slides/export" => exports::export(&params, &ctx),
        "slides/cells" => documents::cells(&params, &ctx),
        "slides/files" => documents::files(&params, &ctx),
        "slides/frontmatter" => documents::frontmatter(&params),
        "slides/deck" => deckio::deck(&params, &ctx),
        "slides/save" => deckio::save(&params, &ctx).await,
        "slides/comments" => deckio::comments(&params, &ctx),
        "slides/save_comments" => deckio::save_comments(&params, &ctx).await,
        "slides/asset" => deckio::asset(&params, &ctx).await,
        "slides/include" => deckio::include(&params, &ctx),
        "slides/decks" => decks::decks(&ctx),
        "slides/render" => renders::render(&params, &ctx).await,
        "slides/share_start" => sharefeed::share_start(&params, &ctx).await,
        "slides/share_state" => sharefeed::share_state(&params, &ctx).await,
        "slides/share_revoke" => sharefeed::share_revoke(&params, &ctx).await,
        "slides/share_stop" => sharefeed::share_stop(&ctx).await,
        "tools/call" => call_tool(&params, &ctx).await,
        "slides/theme" => theming::theme(&params, &ctx).await,
        "slides/templates" => theming::templates(&params, &ctx),
        "slides/theme_check" => theming::theme_check(&params, &ctx).await,
        "slides/trust" => theming::trust(&params, &ctx).await,
        "slides/carry_trust" => theming::carry_trust(&params, &ctx).await,
        "slides/theme_asset" => theming::theme_asset(&params, &ctx),
        _ => Err(Error::NotFound(format!("unknown method {method}"))),
    };
    answer.map_err(|error| match error {
        Error::Internal(defect) => Error::Internal(format!("{method}: {defect}")),
        other => other,
    })
}

/// `tools/call {name, arguments}`: carry out one of the plugin's service tools (the manifest's
/// `service` tools, by name).
async fn call_tool(params: &Value, ctx: &Ctx) -> Result<Value, Error> {
    let name = pytext::member(params, "name")?;
    match name.as_str() {
        Some("render") => renders::tool(pytext::member(params, "arguments")?, ctx).await,
        _ => Err(Error::Internal(format!("KeyError({})", pytext::repr(name)))),
    }
}
