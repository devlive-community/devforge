//! Plugins calling the services of the plugins they depend on: a capability every plugin has,
//! knowing nothing of what the plugins do.
//!
//! A plugin offers a service by declaring it (`[[services]]` with `interface` and `impl`); a
//! plugin that lists it under `[dependencies]` or `[optional-dependencies]` calls it with
//! `services/call` (`{interface, method, args, timeoutMs?}`). The offering plugin is started
//! first if it is not running and gets `plugin/callService`
//! (`{implementation, method, args, caller: {plugin, dir}}`), where `caller` is the calling
//! plugin as the IDE knows it: its id and where it is installed.
//!
//! While it works, the offering plugin may tell the caller about the call with the notification
//! `services/note` (`{plugin, data}`, `plugin` being the caller): the caller gets the event
//! [`NOTE_EVENT`] (`{from, data}`), e.g. the lines of a long call's log for its task. Only a
//! plugin that depends on the sender gets its notes.
//!
//! A call may take up to `timeoutMs` ([`DEFAULT_TIMEOUT`] when not given, at most
//! [`MAX_TIMEOUT`]): services do long work, such as resolving a build's dependencies.
//!
//! Errors: `services.not-found` (`plugin`, `interface`) when no dependency of the caller offers
//! the interface, and the service's own.

use std::time::Duration;

use devforge_base::{Error, PluginId, Result};
use serde::Deserialize;
use serde_json::{Value, json};

use super::Plugins;
use crate::sessions::from_value;

/// The event a plugin gets when a plugin whose service it called tells about the call.
pub const NOTE_EVENT: &str = "platform.service.note";

/// How long a call may take when it does not say.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(120);
/// The longest a call may take.
pub const MAX_TIMEOUT: Duration = Duration::from_secs(60 * 60);

#[derive(Debug, Deserialize)]
struct NoteParams {
    plugin: String,
    #[serde(default)]
    data: Value,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CallParams {
    interface: String,
    method: String,
    #[serde(default)]
    args: Value,
    #[serde(default)]
    timeout_ms: Option<u64>,
}

impl Plugins {
    /// The dependency of `caller` that offers `interface`, and the implementation it names:
    /// the first one in the caller's manifest.
    pub fn service_provider(
        &self,
        caller: &PluginId,
        interface: &str,
    ) -> Result<(PluginId, String)> {
        let missing = || {
            Error::new("services.not-found")
                .with("plugin", caller.as_str())
                .with("interface", interface)
        };
        let record = self.registry().get(caller).ok_or_else(missing)?;
        let manifest = &record.manifest;
        manifest
            .dependencies
            .keys()
            .chain(manifest.optional_dependencies.keys())
            .find_map(|dependency| {
                let provider = self.registry().get(dependency)?;
                provider
                    .manifest
                    .services
                    .iter()
                    .find(|service| service.interface == interface)
                    .map(|service| (dependency.clone(), service.implementation.clone()))
            })
            .ok_or_else(missing)
    }

    /// Calls `method` of the service `interface` that a dependency of `caller` offers, waiting
    /// at most `timeout`.
    pub fn call_service(
        &self,
        caller: &PluginId,
        interface: &str,
        method: &str,
        args: &Value,
        timeout: Duration,
    ) -> Result<Value> {
        let (provider, implementation) = self.service_provider(caller, interface)?;
        let dir = self
            .registry()
            .get(caller)
            .map(|record| record.location.clone())
            .unwrap_or_default();
        let from = json!({ "plugin": caller, "dir": dir });
        self.running(&provider)?
            .call_service(
                &implementation,
                method,
                args,
                &from,
                timeout.min(MAX_TIMEOUT),
            )
            // Whoever hands the failure on, the words for it are those of the plugin it came from.
            .map_err(|error| match error.param("plugin") {
                Some(_) => error,
                None => error.with("plugin", provider.as_str()),
            })
    }

    /// Hands the note `from` sends (`services/note`) to the plugin it names, which must depend
    /// on `from`; answers that plugin. Errors: `services.note-denied` (`from`, `plugin`).
    pub fn service_note(&self, from: &PluginId, params: Value) -> Result<PluginId> {
        let note: NoteParams = from_value(params)?;
        let denied = || {
            Error::new("services.note-denied")
                .with("from", from.as_str())
                .with("plugin", note.plugin.as_str())
        };
        let target = PluginId::parse(&note.plugin).map_err(|_| denied())?;
        let depends = self.registry().get(&target).is_some_and(|record| {
            let manifest = &record.manifest;
            manifest.dependencies.contains_key(from)
                || manifest.optional_dependencies.contains_key(from)
        });
        if !depends {
            return Err(denied());
        }
        self.send_event(
            &target,
            NOTE_EVENT,
            &json!({ "from": from.as_str(), "data": note.data }),
        );
        Ok(target)
    }

    /// Answers a plugin's own `services/*` request.
    pub fn service_request(&self, caller: &PluginId, method: &str, params: Value) -> Result<Value> {
        match method {
            "services/call" => {
                let p: CallParams = from_value(params)?;
                let timeout = p.timeout_ms.map_or(DEFAULT_TIMEOUT, Duration::from_millis);
                self.call_service(caller, &p.interface, &p.method, &p.args, timeout)
            }
            _ => Err(Error::new("process.rpc.method-not-found").with("method", method)),
        }
    }
}

#[cfg(test)]
#[path = "plugin_services_test.rs"]
mod tests;
