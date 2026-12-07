//! Loading WASM plugins for the plugin manager.
//!
//! The component named by `entry` is compiled from the plugin directory and instantiated with
//! the capabilities its manifest asks for. A call that traps or exceeds a limit fails, is
//! reported to the [`FailureRelay`] (enough of them quarantine the plugin) and leaves the
//! instance poisoned; the next call starts a fresh instance, activated again, so one bad call
//! does not take the plugin down. The fresh instance starts without the old one's state.
//! With an [`AotCache`], compiled components are reused between starts.

use std::fs;
use std::sync::{Arc, Mutex, MutexGuard};

use devforge_base::{Error, PluginId, Result};
use devforge_ext::Scope;
use devforge_plugin_manager::{FailureRelay, PluginInstance, PluginLoader, PluginRecord};
use devforge_plugin_manifest::{Capabilities, Runtime};
use serde_json::Value;
use wasmtime::component::Component;

use crate::aot::AotCache;
use crate::api::HostApi;
use crate::instance::{WasmEngine, WasmPlugin};
use crate::limits::Limits;

/// Starts WASM plugins. One per application, shared by all of them.
pub struct WasmLoader {
    engine: WasmEngine,
    api: Arc<dyn HostApi>,
    limits: Limits,
    failures: Option<Arc<FailureRelay>>,
    aot: Option<Arc<AotCache>>,
}

impl std::fmt::Debug for WasmLoader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WasmLoader")
            .field("limits", &self.limits)
            .finish_non_exhaustive()
    }
}

impl WasmLoader {
    pub fn new(engine: WasmEngine, api: Arc<dyn HostApi>) -> Self {
        Self {
            engine,
            api,
            limits: Limits::default(),
            failures: None,
            aot: None,
        }
    }

    #[must_use]
    pub fn with_limits(mut self, limits: Limits) -> Self {
        self.limits = limits;
        self
    }

    /// Keeps compiled components between starts.
    #[must_use]
    pub fn with_aot_cache(mut self, cache: Arc<AotCache>) -> Self {
        self.aot = Some(cache);
        self
    }

    /// Where traps and exceeded limits are reported.
    #[must_use]
    pub fn with_failures(mut self, relay: Arc<FailureRelay>) -> Self {
        self.failures = Some(relay);
        self
    }
}

impl PluginLoader for WasmLoader {
    fn load(&self, record: &PluginRecord, scope: &Arc<Scope>) -> Result<Arc<dyn PluginInstance>> {
        let manifest = &record.manifest;
        let id = manifest.id().clone();
        if manifest.plugin.runtime != Some(Runtime::Wasm) {
            return Err(Error::new("wasm.runtime.mismatch").with("plugin", id.as_str()));
        }
        let entry = manifest
            .plugin
            .entry
            .as_deref()
            .ok_or_else(|| Error::new("manifest.entry.missing").with("plugin", id.as_str()))?;
        let path = record.location.join(entry);
        let bytes = fs::read(&path).map_err(|e| {
            Error::new("wasm.entry.unreadable")
                .with("plugin", id.as_str())
                .with("path", path.display().to_string())
                .with("reason", e.to_string())
        })?;
        let component = match &self.aot {
            Some(cache) => cache.compile(&self.engine, &bytes)?.0,
            None => self.engine.compile(&bytes)?,
        };
        let capabilities = Capabilities::from_permissions(&manifest.permissions);
        let factory = Factory {
            engine: self.engine.clone(),
            component,
            api: Arc::clone(&self.api),
            limits: self.limits,
            capabilities,
            plugin: id,
        };
        let current = factory.instantiate()?;
        let instance = Arc::new(WasmInstance {
            factory,
            current: Mutex::new(Arc::new(current)),
            failures: self.failures.clone(),
        });
        scope.track("wasm-instance", &instance);
        Ok(instance)
    }
}

/// Everything needed to start the plugin again.
struct Factory {
    engine: WasmEngine,
    component: Component,
    api: Arc<dyn HostApi>,
    limits: Limits,
    capabilities: Capabilities,
    plugin: PluginId,
}

impl Factory {
    fn instantiate(&self) -> Result<WasmPlugin> {
        self.engine.instantiate(
            self.plugin.clone(),
            &self.component,
            Arc::clone(&self.api),
            self.limits,
            self.capabilities.clone(),
        )
    }
}

struct WasmInstance {
    factory: Factory,
    current: Mutex<Arc<WasmPlugin>>,
    failures: Option<Arc<FailureRelay>>,
}

fn is_runtime_failure(error: &Error) -> bool {
    error.code() == "wasm.trap" || error.code().starts_with("wasm.limit.")
}

impl WasmInstance {
    fn current(&self) -> MutexGuard<'_, Arc<WasmPlugin>> {
        self.current.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// The instance to call: the current one, or a fresh, activated one if it was poisoned.
    fn live(&self) -> Result<Arc<WasmPlugin>> {
        let mut current = self.current();
        if current.is_poisoned() {
            tracing::info!(plugin = %self.factory.plugin, "restarting a poisoned wasm instance");
            let fresh = self.factory.instantiate()?;
            fresh.activate()?;
            *current = Arc::new(fresh);
        }
        Ok(Arc::clone(&current))
    }

    /// Runs `call` on the live instance and reports runtime failures.
    fn run<T>(&self, call: impl FnOnce(&WasmPlugin) -> Result<T>) -> Result<T> {
        let result = self.live().and_then(|plugin| call(&plugin));
        if let Err(error) = &result
            && is_runtime_failure(error)
            && let Some(relay) = &self.failures
        {
            relay.report(&self.factory.plugin, error.clone(), false);
        }
        result
    }
}

impl PluginInstance for WasmInstance {
    fn activate(&self) -> Result<()> {
        // A poisoned instance is replaced by an activated one, so only activate a sound one.
        let plugin = Arc::clone(&self.current());
        if plugin.is_poisoned() {
            return self.live().map(drop);
        }
        self.run(|_| plugin.activate())
    }

    fn deactivate(&self) -> Result<()> {
        let plugin = Arc::clone(&self.current());
        if plugin.is_poisoned() {
            return Ok(());
        }
        self.run(|_| plugin.deactivate())
    }

    fn export_state(&self) -> Result<Option<Value>> {
        self.run(WasmPlugin::export_state)
    }

    fn import_state(&self, state: &Value) -> Result<()> {
        self.run(|plugin| plugin.import_state(state))
    }

    fn handle_command(&self, id: &str, args: &Value) -> Result<Value> {
        self.run(|plugin| plugin.handle_command(id, args))
    }

    fn handle_event(&self, topic: &str, event: &Value) -> Result<()> {
        self.run(|plugin| plugin.handle_event(topic, event))
    }

    fn call_extension(&self, implementation: &str, method: &str, args: &Value) -> Result<Value> {
        self.run(|plugin| plugin.call_extension(implementation, method, args))
    }
}

#[cfg(test)]
#[path = "loader_test.rs"]
mod tests;
