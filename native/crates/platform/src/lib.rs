//! Platform: the plugin registry and its pages, the plugin route and its service halves (processes,
//! or halves linked into the app), the bus, the agent endpoint, trust and the page's answers to
//! the host's requests.

mod bus;
mod buspage;
mod hostreq;
mod manifest;
mod mcp;
mod page_requests;
mod plugins;
mod private_sites;
mod pyrepr;
mod routes;
mod service;
mod services;
mod tree;
mod trust;

use std::fmt::Write;
use std::sync::{Arc, Weak};

use futures::future::BoxFuture;
use serde_json::Value;
use skyde_core::error::{Error, Result};
use skyde_core::shared::Plugins as FileKinds;
use skyde_core::{Config, Host, Registry};

use bus::BusHub;
use buspage::PageReaders;
use page_requests::PageRequests;
use plugins::Plugins;
use private_sites::PrivateSites;
use service::Context;
use services::Services;
use trust::Trust;

/// The start of a service half linked into the app: it serves the host on the in-memory stream it
/// is given, as a process half serves it on stdin and stdout (docs/PLUGINS.md).
pub type LinkedHalf = fn(tokio::io::DuplexStream) -> BoxFuture<'static, ()>;

/// The service halves linked into the app, by the name a manifest's `service.linked` gives. The
/// app lists them; the host's parts name none.
pub type Linked = &'static [(&'static str, LinkedHalf)];

/// What the platform's routes, ops and hooks share: the plugins found at start, the trust list,
/// the hosts allowed on the private network, the requests in flight to the page, the services, the bus and the pages' bus readers.
pub(crate) struct Platform {
    plugins: Plugins,
    trust: Trust,
    private_sites: Arc<PrivateSites>,
    requests: PageRequests,
    services: Services,
    bus: Arc<BusHub>,
    readers: PageReaders,
    linked: Linked,
}

/// The plugin registry's answers about files and services, for the parts that open documents.
struct PluginFiles {
    platform: Arc<Platform>,
    host: Weak<Host>,
}

impl FileKinds for PluginFiles {
    fn owner(&self, path: &str) -> Option<String> {
        self.platform
            .plugins
            .owner(path)
            .map(|plugin| plugin.id.clone())
    }

    fn check_open(&self, path: &str, named: Option<&str>) -> Result<()> {
        self.platform
            .plugins
            .check_open(path, named)
            .map_err(Error::refused)
    }

    fn call<'a>(
        &'a self,
        plugin: &'a str,
        method: &'a str,
        params: Value,
    ) -> BoxFuture<'a, Result<Value>> {
        Box::pin(async move {
            let host = self
                .host
                .upgrade()
                .ok_or_else(|| Error::refused("the host is stopping"))?;
            let ctx = Context {
                host,
                platform: Arc::clone(&self.platform),
            };
            let method = format!("{plugin}/{method}");
            let asked = self
                .platform
                .services
                .call(&ctx, plugin, &method, params)
                .await;
            asked.map_err(|error| Error::refused(error.message))
        })
    }
}

/// `bytes` as lowercase hex.
pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        // writing to a String cannot fail
        let _ = write!(text, "{byte:02x}");
        text
    })
}

/// Add this part's ops, routes and hooks to `registry`; `config` is the host's start-up
/// configuration and `linked` the service halves the app carries. The plugins of
/// `config.plugins` are read here, so a skipped one is printed before the host prints its URL.
pub fn register(registry: &mut Registry, config: &Config, linked: Linked) {
    let platform = Arc::new(Platform {
        plugins: Plugins::discover(&config.plugins, linked),
        trust: Trust::new(config.state_dir.join("trust.json")),
        private_sites: Arc::new(PrivateSites::new(
            config.state_dir.join("private_sites.json"),
        )),
        requests: PageRequests::default(),
        services: Services::default(),
        bus: BusHub::new(),
        readers: PageReaders::default(),
        linked,
    });
    registry.routes(routes::routes(Arc::clone(&platform)));
    services::register(registry, &platform);
    buspage::register_ops(registry, &platform);
    buspage::register_hooks(registry, &platform);
    registry.on_start(Arc::new(move |host: &Arc<Host>| {
        // each fact is set once, by this hook
        let _ = host.bus.set(platform.bus.clone());
        let _ = host.private_sites.set(platform.private_sites.clone());
        let files = PluginFiles {
            platform: Arc::clone(&platform),
            host: Arc::downgrade(host),
        };
        let _ = host.plugins.set(Arc::new(files));
    }));
}
