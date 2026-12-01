//! The session state every page sees: the snapshot sent in `hello` and patched by `state` events.

use std::sync::Mutex;

use serde_json::{Map, Value, json};

/// The connection and kernel state (`conn`, `kernel`, `target`, `detail`, `cwd`), owned by
/// whichever part runs the session; the core only keeps the snapshot and announces changes.
#[derive(Debug)]
pub struct SessionState {
    fields: Mutex<Map<String, Value>>,
}

impl Default for SessionState {
    fn default() -> Self {
        let Value::Object(fields) = json!({
            "conn": "disconnected", "kernel": "none", "target": null, "detail": "", "cwd": null
        }) else {
            unreachable!("a JSON object literal is an object")
        };
        Self {
            fields: Mutex::new(fields),
        }
    }
}

impl SessionState {
    /// The `state` event as it stands now.
    pub fn event(&self) -> Value {
        let mut event = self.lock().clone();
        event.insert("ev".into(), "state".into());
        Value::Object(event)
    }

    /// Merge `patch` (an object of state fields) into the snapshot and return the new `state`
    /// event, for the caller to emit.
    pub fn patch(&self, patch: Map<String, Value>) -> Value {
        self.lock().extend(patch);
        self.event()
    }

    /// One field of the snapshot (`Value::Null` when it is absent).
    pub fn get(&self, field: &str) -> Value {
        self.lock().get(field).cloned().unwrap_or(Value::Null)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Map<String, Value>> {
        // a poisoned lock only means another thread panicked mid-update: the map is still valid
        self.fields
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}
