//! The `web_open` op: make a `{web}` item of the open deck reachable through the web listener.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::json;
use skyde_core::error::{Error, Result};
use skyde_core::protocol::events::Web as WebEvent;
use skyde_core::protocol::ops::WebOpen;
use skyde_core::{Host, OpCall};

use crate::proxy::WebProxy;
use crate::sharing::SharingImpl;
use crate::site::{Site, Upstream, percent_decoded};

/// The longest item id.
const MAX_ID: usize = 40;

/// What the op needs: the proxy that serves the items, and the share (its port is not a target).
pub struct Web {
    /// The web listener's state.
    pub proxy: Arc<WebProxy>,
    /// The share listener.
    pub sharing: Arc<SharingImpl>,
    /// How site hosts are resolved and dialled (the system's; a test plays its own).
    pub net: Arc<dyn skyde_fetch::Network>,
    /// The host's state folder: its documents may be shown as a site, as the workspace's are.
    pub state_dir: PathBuf,
}

/// An item id: 1-40 letters, digits, `_` or `-`.
fn is_item_id(id: &str) -> bool {
    (1..=MAX_ID).contains(&id.chars().count())
        && id
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '-')
}

/// The `{web}` items the deck's owning plugin lists, as (id, port, base).
async fn deck_items(host: &Host) -> Option<Vec<(Option<String>, u16, bool)>> {
    let document = crate::state_of(host).document?;
    let root = crate::state_of(host).root?;
    let (document, root) = (
        std::fs::canonicalize(&document).ok()?,
        std::fs::canonicalize(&root).ok()?,
    );
    let relative = document.strip_prefix(Path::new(&root)).ok()?;
    let plugins = host.plugins.get()?;
    let owner = plugins.owner(&document.to_string_lossy())?;
    let cells = plugins
        .call(&owner, "cells", json!({"path": relative.to_string_lossy()}))
        .await
        .ok()?;
    let items = cells["web"].as_array()?;
    Some(
        items
            .iter()
            .filter_map(|item| {
                let port = u16::try_from(item["port"].as_u64()?).ok()?;
                Some((
                    item["id"].as_str().map(str::to_owned),
                    port,
                    item["base"].as_bool().unwrap_or(false),
                ))
            })
            .collect(),
    )
}

/// The upstream a `site` names: an http(s) URL (read from public addresses, and from private
/// ones when the user allowed its host), `about:blank`, or a `file:` document inside the
/// workspace or the state folder (its folder is served).
///
/// # Errors
/// The site is not allowed to be shown, or an http(s) host is on a private network the user has
/// not allowed ([`Error::PrivateSite`]: the page asks the user and opens the site again).
async fn upstream_of(web: &Web, host: &Host, site: &str) -> Result<Upstream> {
    if site == "about:blank" {
        return Ok(Upstream::Blank);
    }
    if let Some(path) = site.strip_prefix("file://") {
        let document = std::fs::canonicalize(percent_decoded(path))
            .map_err(|_| Error::refused("site refused: no such document"))?;
        let workspace = crate::state_of(host).root;
        let allowed = [workspace, Some(web.state_dir.clone())]
            .into_iter()
            .flatten()
            .filter_map(|root| std::fs::canonicalize(root).ok())
            .any(|root| document.starts_with(root));
        let folder = document.parent().filter(|_| allowed && document.is_file());
        return folder
            .map(|folder| Upstream::Folder(folder.to_path_buf()))
            .ok_or_else(|| Error::refused("site refused: not a document of this workspace"));
    }
    http_upstream(host, &*web.net, site).await
}

/// The upstream of the http(s) `site`: refused AT ONCE when its host is on a private network
/// the user has not allowed, because only the user can cure that.
async fn http_upstream(
    host: &Host,
    net: &dyn skyde_fetch::Network,
    site: &str,
) -> Result<Upstream> {
    let target = skyde_fetch::Target::parse(site)
        .map_err(|refused| Error::refused(format!("site refused: {refused}")))?;
    let allowed = host
        .private_sites
        .get()
        .map(|sites| sites.allowed())
        .unwrap_or_default();
    // A name that does not resolve, or any other refusal, is left to the fetch, which says so in
    // the site's own frame.
    if let Err(skyde_fetch::Blocked::PrivateSite(private)) =
        skyde_fetch::resolve_checked(&target.host, net, &allowed).await
    {
        return Err(Error::PrivateSite {
            host: private.host.to_ascii_lowercase(),
            address: private.address.to_string(),
        });
    }
    Ok(Upstream::Url {
        url: site.to_owned(),
        allowed,
    })
}

/// `web_open {id, site, script?}`: show a site (see [`upstream_of`]) at the item `id`, with
/// `script` added to its HTML documents; answers the `web` event like an app's item.
async fn open_site(web: &Web, host: &Host, op: WebOpen, site: &str) -> Result<()> {
    if !is_item_id(&op.id) {
        return Err(Error::refused("web item refused: bad item id"));
    }
    let upstream = upstream_of(web, host, site).await?;
    web.proxy.open_site(
        &op.id,
        Site {
            upstream,
            script: op.script.unwrap_or_default(),
        },
    );
    host.send(&WebEvent {
        origin: web.proxy.origin(),
        token: web.proxy.mint(&op.id),
        id: op.id,
    });
    Ok(())
}

/// `web_open {id, port, base?}`: allowed only for a `{web}` item of the open deck (by port) and
/// never for the host's own ports. Answers with a `web` event: the origin and the item's token.
///
/// # Errors
/// The item is not one of the saved deck's, names a port of this app, or the session is not
/// connected.
pub async fn web_open(web: Arc<Web>, op: WebOpen, call: OpCall) -> Result<()> {
    let host = &call.host;
    if let Some(site) = op.site.clone() {
        return open_site(&web, host, op, &site).await;
    }
    let base = op.base.unwrap_or(false);
    let Some(items) = deck_items(host).await else {
        return Err(Error::refused(
            "Save the deck to open this web item (the saved deck has no such {web} item)",
        ));
    };
    let own = [
        host.address.get().map(std::net::SocketAddr::port),
        Some(web.proxy.port()),
        Some(web.sharing.port()),
    ];
    if own.contains(&Some(op.port)) {
        return Err(Error::refused(format!(
            "web item refused: port {} is this app's own",
            op.port
        )));
    }
    if !is_item_id(&op.id) {
        return Err(Error::refused("web item refused: bad item id"));
    }
    let declared = items.iter().any(|(id, port, item_base)| {
        *port == op.port && *item_base == base && id.as_deref().is_none_or(|id| id == op.id)
    });
    if !declared {
        return Err(Error::refused(format!(
            "Save the deck to open this web item (port {} is not a {{web}} item of the saved deck)",
            op.port
        )));
    }
    if host
        .connection
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .is_none()
    {
        return Err(Error::refused("not connected: connect first"));
    }
    web.proxy.open(&op.id, op.port, base);
    host.send(&WebEvent {
        origin: web.proxy.origin(),
        token: web.proxy.mint(&op.id),
        id: op.id,
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::net::{IpAddr, SocketAddr};

    use skyde_core::shared::PrivateSites;
    use skyde_fetch::{Boxed, Network};
    use tokio::net::TcpStream;

    use super::*;

    #[test]
    fn an_item_id_is_one_to_forty_word_characters_or_dashes() {
        assert!(is_item_id("w1") && is_item_id("a-b_c") && is_item_id(&"x".repeat(40)));
        for bad in ["", "a b", "a/b", "../x", &"x".repeat(41)] {
            assert!(!is_item_id(bad), "{bad:?}");
        }
    }

    /// A resolver that answers one address for every name; nothing is ever dialled.
    struct Resolves(IpAddr);

    impl Network for Resolves {
        fn resolve<'a>(&'a self, _host: &'a str) -> Boxed<'a, std::io::Result<Vec<IpAddr>>> {
            Box::pin(async move { Ok(vec![self.0]) })
        }

        fn dial(&self, _address: SocketAddr) -> Boxed<'_, std::io::Result<TcpStream>> {
            Box::pin(async move { Err(std::io::Error::other("a test dials nothing")) })
        }
    }

    /// The fact the platform sets: a fixed set of allowed hosts.
    struct Allowed(BTreeSet<String>);

    impl PrivateSites for Allowed {
        fn allowed(&self) -> BTreeSet<String> {
            self.0.clone()
        }
    }

    #[tokio::test]
    async fn a_site_on_a_private_network_is_refused_at_once_until_its_host_is_allowed() {
        let folder = tempfile::tempdir().unwrap();
        let host = crate::probe::host(folder.path());
        let nas = Resolves("10.182.17.56".parse().unwrap());
        let refused = http_upstream(&host, &nas, "https://NAS.example:8443/docs/").await;
        // RFC 1918 space, refused with the typed answer (the host in lower case, the address)
        assert!(matches!(
            refused,
            Err(Error::PrivateSite { ref host, ref address })
                if host == "nas.example" && address == "10.182.17.56"
        ));
        // another host being allowed does not help this one
        let other = Allowed(BTreeSet::from(["other.example".to_owned()]));
        assert!(host.private_sites.set(Arc::new(other)).is_ok());
        assert!(
            http_upstream(&host, &nas, "https://nas.example/")
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn an_allowed_private_host_opens_and_loopback_and_public_sites_are_left_to_the_fetch() {
        let folder = tempfile::tempdir().unwrap();
        let host = crate::probe::host(folder.path());
        let allowed = Allowed(BTreeSet::from(["nas.example".to_owned()]));
        assert!(host.private_sites.set(Arc::new(allowed)).is_ok());
        let nas = Resolves("172.16.4.2".parse().unwrap());
        let opened = http_upstream(&host, &nas, "https://nas.example/")
            .await
            .unwrap();
        assert!(matches!(
            opened,
            Upstream::Url { allowed, .. } if allowed.contains("nas.example")
        ));
        // loopback is not private-network space: no question to ask, the fetch refuses it
        let loopback = Resolves("127.0.0.1".parse().unwrap());
        assert!(
            http_upstream(&host, &loopback, "https://nas.example/")
                .await
                .is_ok()
        );
        // a public address needs no allowance
        let public = Resolves("93.184.216.34".parse().unwrap());
        assert!(
            http_upstream(&host, &public, "https://docs.example/")
                .await
                .is_ok()
        );
        assert!(
            http_upstream(&host, &public, "ftp://docs.example/")
                .await
                .is_err()
        );
    }
}
