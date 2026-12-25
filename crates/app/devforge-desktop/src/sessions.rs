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

type Observer = Box<dyn Fn() + Send + Sync>;

/// Sessions to notify (a closed one is dropped on the next notification), and observers in
/// the core that follow the same changes.
#[derive(Default)]
pub struct Listeners {
    endpoints: Mutex<Vec<Endpoint>>,
    observers: Mutex<Vec<Observer>>,
}

impl std::fmt::Debug for Listeners {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Listeners")
            .field("sessions", &lock(&self.endpoints).len())
            .field("observers", &lock(&self.observers).len())
            .finish()
    }
}

impl Listeners {
    /// Calls `observer` on every notification.
    pub fn observe(&self, observer: impl Fn() + Send + Sync + 'static) {
        lock(&self.observers).push(Box::new(observer));
    }

    /// Tells the session behind `endpoint` about future notifications.
    pub fn listen(&self, endpoint: Endpoint) {
        lock(&self.endpoints).push(endpoint);
    }

    pub fn notify(&self, method: &str, params: Value) {
        let message = Message::notification(method, params);
        lock(&self.endpoints).retain(|endpoint| endpoint.send(&message).is_ok());
        for observer in lock(&self.observers).iter() {
            observer();
        }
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

/// The session of each window, for what concerns one window only.
#[derive(Debug, Default)]
pub struct Windows {
    endpoints: Mutex<std::collections::HashMap<String, Endpoint>>,
}

impl Windows {
    pub fn register(&self, window: &str, endpoint: Endpoint) {
        lock(&self.endpoints).insert(window.to_string(), endpoint);
    }

    pub fn remove(&self, window: &str) {
        lock(&self.endpoints).remove(window);
    }

    /// The windows that have a session.
    pub fn labels(&self) -> Vec<String> {
        lock(&self.endpoints).keys().cloned().collect()
    }

    /// Sends a notification to `window`'s page; `false` if it has no session.
    pub fn notify(&self, window: &str, method: &str, params: Value) -> bool {
        let message = Message::notification(method, params);
        lock(&self.endpoints)
            .get(window)
            .is_some_and(|endpoint| endpoint.send(&message).is_ok())
    }

    /// Sends a notification to every window's page.
    pub fn notify_all(&self, method: &str, params: Value) {
        let message = Message::notification(method, params);
        for endpoint in lock(&self.endpoints).values() {
            // A window closing is forgotten by `remove`.
            let _ = endpoint.send(&message);
        }
    }
}
