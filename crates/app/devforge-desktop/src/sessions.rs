//! Helpers shared by the core's services: telling open sessions about changes, and moving
//! method parameters and results in and out of JSON.

use std::sync::{Mutex, MutexGuard};

use devforge_base::{Error, Result};
use devforge_protocol::{Endpoint, Message};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

/// Sessions to notify; a closed one is dropped on the next notification.
#[derive(Debug, Default)]
pub struct Listeners {
    endpoints: Mutex<Vec<Endpoint>>,
}

impl Listeners {
    /// Tells the session behind `endpoint` about future notifications.
    pub fn listen(&self, endpoint: Endpoint) {
        lock(&self.endpoints).push(endpoint);
    }

    pub fn notify(&self, method: &str, params: Value) {
        let message = Message::notification(method, params);
        lock(&self.endpoints).retain(|endpoint| endpoint.send(&message).is_ok());
    }
}

pub(crate) fn to_value<T: Serialize>(value: &T) -> Result<Value> {
    serde_json::to_value(value)
        .map_err(|e| Error::new("protocol.result.invalid").with("reason", e.to_string()))
}

pub(crate) fn from_value<T: for<'de> Deserialize<'de>>(params: Value) -> Result<T> {
    serde_json::from_value(params)
        .map_err(|e| Error::new("protocol.params.invalid").with("reason", e.to_string()))
}
