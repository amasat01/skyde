//! The web part: the `web_open` op and the web listener that proxies a deck's `{web}` items on an
//! origin of its own, sharing a presentation with other devices (the share listener, the
//! `Sharing` fact the platform part's `host/share_*` requests use) and the Mac's appearance sent
//! to pages.

mod appearance;
mod cert;
mod forward;
mod pages;
#[cfg(test)]
mod probe;
mod proxy;
mod share_server;
mod sharing;
mod site;
mod tls_listener;
mod tokens;
mod webop;

use std::sync::Arc;

use skyde_core::pages::Frame;
use skyde_core::protocol::ops::WebOpen;
use skyde_core::shared::Opened;
use skyde_core::{Config, Host, Registry};

use appearance::Appearance;
use proxy::WebProxy;
use sharing::SharingImpl;
use webop::Web;

/// What is open on this Mac now.
fn state_of(host: &Host) -> Opened {
    host.opened
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

/// Add this part's ops, routes and hooks to `registry`; `config` is the host's start-up
/// configuration (`share_bind`, `appearance`).
pub fn register(registry: &mut Registry, config: &Config) {
    let appearance = Appearance::new(config.appearance);
    let (bind, frontend, cert_dir) = (
        config.share_bind,
        config.frontend.clone(),
        config.state_dir.join("share"),
    );
    let state_dir = config.state_dir.clone();
    let started: Arc<std::sync::OnceLock<Arc<Web>>> = Arc::default();

    let (starting, watcher) = (Arc::clone(&started), Arc::clone(&appearance));
    registry.on_start(Arc::new(move |host| {
        let proxy = WebProxy::new(Arc::downgrade(host));
        match proxy::bind().and_then(|listener| proxy.serve(listener)) {
            Ok(()) => {
                let _ = host.web_origin.set(proxy.origin());
            }
            Err(error) => eprintln!("skyde-host: the web listener did not start: {error}"),
        }
        let sharing = SharingImpl::new(
            Arc::downgrade(host),
            bind,
            frontend.clone(),
            cert_dir.clone(),
        );
        let _ = host
            .sharing
            .set(Arc::clone(&sharing) as Arc<dyn skyde_core::shared::Sharing>);
        let _ = starting.set(Arc::new(Web {
            proxy,
            sharing,
            net: Arc::new(skyde_fetch::System),
            state_dir: state_dir.clone(),
        }));
        tokio::spawn(Arc::clone(&watcher).watch(Arc::clone(host)));
    }));
    let opening = Arc::clone(&started);
    registry.op::<WebOpen, _, _>(move |op, call| {
        let web = opening.get().cloned();
        async move {
            let web = web.ok_or_else(|| skyde_core::Error::refused("the host is starting"))?;
            webop::web_open(web, op, call).await
        }
    });
    let reading = Arc::clone(&started);
    registry.hello(
        "plugin_events",
        Arc::new(move |_host| {
            let latest = reading.get().and_then(|web| web.sharing.latest());
            serde_json::Value::Array(latest.into_iter().collect())
        }),
    );
    registry.on_page_open(Arc::new(move |_host, page| {
        let (appearance, page) = (Arc::clone(&appearance), Arc::clone(page));
        // the Mac's settings, to this page only; changes are broadcast
        tokio::spawn(async move {
            if let Some(event) = appearance.current().await {
                page.put(Frame::Event(event));
            }
        });
    }));
    let closing = Arc::clone(&started);
    registry.on_disconnect(Arc::new(move |_host, _ended| {
        let web = closing.get().cloned();
        Box::pin(async move {
            // the items are closed with the connection
            if let Some(web) = web {
                web.proxy.close_all();
            }
        })
    }));
    let stopping = started;
    registry.on_shutdown(Arc::new(move |_host| {
        let web = stopping.get().cloned();
        Box::pin(async move {
            if let Some(web) = web {
                web.proxy.stop.cancel();
                web.sharing.end();
            }
        })
    }));
}
