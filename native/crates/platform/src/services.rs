//! The service halves of the plugins, created on first use, and the `service_call` op.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::Value;
use skyde_core::error::{Error, Result};
use skyde_core::pages::Frame;
use skyde_core::protocol::events::{ServiceOutcome, ServiceResult};
use skyde_core::protocol::ops::ServiceCall;
use skyde_core::{OpCall, Registry, host::event_value};

use crate::Platform;
use crate::pyrepr::repr_str;
use crate::service::{Context, Service, ServiceError};

/// The services of the loaded plugins.
#[derive(Default)]
pub(crate) struct Services {
    running: Mutex<HashMap<String, Arc<Service>>>,
}

impl Services {
    /// The service of plugin `id`.
    fn of(&self, platform: &Platform, id: &str) -> Result<Arc<Service>, ServiceError> {
        let plugin = platform
            .plugins
            .get(id)
            .filter(|plugin| plugin.has_service());
        let Some(plugin) = plugin else {
            return Err(ServiceError::new(format!(
                "plugin {} has no service half",
                repr_str(id)
            )));
        };
        let mut running = self.running.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(Arc::clone(
            running
                .entry(id.to_owned())
                .or_insert_with(|| Arc::new(Service::new(plugin.clone()))),
        ))
    }

    /// Call `method` of the service of plugin `id`, starting it when it does not run.
    ///
    /// # Errors
    /// The plugin has no service half, or the service failed (see [`Service::call`]).
    pub(crate) async fn call(
        &self,
        ctx: &Context,
        id: &str,
        method: &str,
        params: Value,
    ) -> Result<Value, ServiceError> {
        self.of(&ctx.platform, id)?.call(ctx, method, params).await
    }

    /// Stop every running service; each starts again at its next call.
    pub(crate) async fn stop_all(&self) {
        let all: Vec<Arc<Service>> = self
            .running
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .cloned()
            .collect();
        futures::future::join_all(all.iter().map(|service| service.stop())).await;
    }
}

/// `service_call {id, method, params}`: forward to the service; the answer reaches the asking
/// page only, as a `service_result` event with the same id.
async fn service_call(platform: Arc<Platform>, op: ServiceCall, call: OpCall) -> Result<()> {
    let Some((plugin, _)) = op
        .method
        .split_once('/')
        .filter(|(_, name)| !name.is_empty())
    else {
        return Err(Error::refused("service_call: method is <plugin id>/<name>"));
    };
    let ctx = Context {
        host: call.host,
        platform: Arc::clone(&platform),
    };
    let params = op
        .params
        .unwrap_or_else(|| Value::Object(serde_json::Map::new()));
    let outcome = match platform
        .services
        .call(&ctx, plugin, &op.method, params)
        .await
    {
        Ok(result) => ServiceOutcome::Result { result },
        Err(error) => ServiceOutcome::Failed {
            error: error.message,
            untrusted: error.untrusted.map(|info| *info),
        },
    };
    call.page.put(Frame::Event(event_value(&ServiceResult {
        id: op.id,
        outcome,
    })));
    Ok(())
}

/// Register the `service_call` op and stop the services at shutdown and whenever what is open
/// changes (each starts afresh and is told the new folder).
pub(crate) fn register(registry: &mut Registry, platform: &Arc<Platform>) {
    let shared = Arc::clone(platform);
    registry.op(move |op: ServiceCall, call: OpCall| service_call(Arc::clone(&shared), op, call));
    let shared = Arc::clone(platform);
    registry.on_opened(Arc::new(move |_| {
        let platform = Arc::clone(&shared);
        Box::pin(async move { platform.services.stop_all().await })
    }));
    let shared = Arc::clone(platform);
    registry.on_shutdown(Arc::new(move |_| {
        let platform = Arc::clone(&shared);
        Box::pin(async move { platform.services.stop_all().await })
    }));
}
