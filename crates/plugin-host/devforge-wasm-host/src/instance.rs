//! Compiling components and running plugin instances.

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, MutexGuard};

use devforge_base::{Error, PluginId, Result};
use serde_json::Value;
use wasmtime::component::{Component, HasSelf, Linker, ResourceTable};
use wasmtime::{Config, Engine, Store};
use wasmtime_wasi::WasiCtxBuilder;

use crate::api::HostApi;
use crate::bindings::PluginWorld;
use crate::host::{HostState, plugin_error};

/// Shared compiler and linker. One per application.
#[derive(Clone)]
pub struct WasmEngine {
    engine: Engine,
    linker: Arc<Linker<HostState>>,
}

impl std::fmt::Debug for WasmEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WasmEngine").finish_non_exhaustive()
    }
}

fn engine_error(code: &'static str, error: &wasmtime::Error) -> Error {
    Error::new(code).with("reason", format!("{error:#}"))
}

impl WasmEngine {
    pub fn new() -> Result<Self> {
        let mut config = Config::new();
        config.wasm_component_model(true);
        let engine = Engine::new(&config).map_err(|e| engine_error("wasm.engine.failed", &e))?;
        let mut linker = Linker::new(&engine);
        wasmtime_wasi::p2::add_to_linker_sync(&mut linker)
            .map_err(|e| engine_error("wasm.engine.failed", &e))?;
        PluginWorld::add_to_linker::<_, HasSelf<_>>(&mut linker, |state| state)
            .map_err(|e| engine_error("wasm.engine.failed", &e))?;
        Ok(Self {
            engine,
            linker: Arc::new(linker),
        })
    }

    /// Compiles a component.
    pub fn compile(&self, bytes: &[u8]) -> Result<Component> {
        Component::new(&self.engine, bytes).map_err(|e| engine_error("wasm.component.invalid", &e))
    }

    /// Instantiates `component` for `plugin`. The instance is not activated yet.
    pub fn instantiate(
        &self,
        plugin: PluginId,
        component: &Component,
        api: Arc<dyn HostApi>,
    ) -> Result<WasmPlugin> {
        let state = HostState {
            plugin: plugin.clone(),
            api,
            cancelled: Arc::new(AtomicBool::new(false)),
            wasi: WasiCtxBuilder::new().build(),
            table: ResourceTable::new(),
        };
        let mut store = Store::new(&self.engine, state);
        let bindings =
            PluginWorld::instantiate(&mut store, component, &self.linker).map_err(|e| {
                engine_error("wasm.instantiate.failed", &e).with("plugin", plugin.as_str())
            })?;
        Ok(WasmPlugin {
            plugin,
            inner: Mutex::new(Inner {
                store,
                bindings,
                poisoned: false,
            }),
        })
    }
}

struct Inner {
    store: Store<HostState>,
    bindings: PluginWorld,
    /// A trap leaves the instance in an unknown state; it refuses further calls.
    poisoned: bool,
}

/// One running plugin instance. Calls are serialized.
pub struct WasmPlugin {
    plugin: PluginId,
    inner: Mutex<Inner>,
}

impl std::fmt::Debug for WasmPlugin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WasmPlugin")
            .field("plugin", &self.plugin)
            .finish_non_exhaustive()
    }
}

fn parse(text: &str) -> Result<Value> {
    serde_json::from_str(text)
        .map_err(|err| Error::new("plugin.result.invalid-json").with("reason", err.to_string()))
}

impl WasmPlugin {
    pub fn id(&self) -> &PluginId {
        &self.plugin
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn is_poisoned(&self) -> bool {
        self.lock().poisoned
    }

    /// Runs one export call; traps poison the instance and become `wasm.trap`.
    fn call<T>(
        &self,
        export: &'static str,
        f: impl FnOnce(&PluginWorld, &mut Store<HostState>) -> wasmtime::Result<T>,
    ) -> Result<T> {
        let mut inner = self.lock();
        if inner.poisoned {
            return Err(Error::new("wasm.instance.poisoned").with("plugin", self.plugin.as_str()));
        }
        let Inner {
            store, bindings, ..
        } = &mut *inner;
        match f(bindings, store) {
            Ok(value) => Ok(value),
            Err(error) => {
                inner.poisoned = true;
                Err(engine_error("wasm.trap", &error)
                    .with("plugin", self.plugin.as_str())
                    .with("export", export))
            }
        }
    }

    pub fn activate(&self) -> Result<()> {
        self.call("activate", |b, s| {
            b.devforge_platform_plugin().call_activate(s)
        })?
        .map_err(plugin_error)
    }

    pub fn deactivate(&self) -> Result<()> {
        self.call("deactivate", |b, s| {
            b.devforge_platform_plugin().call_deactivate(s)
        })
    }

    pub fn handle_command(&self, id: &str, args: &Value) -> Result<Value> {
        let text = self
            .call("handle-command", |b, s| {
                b.devforge_platform_plugin()
                    .call_handle_command(s, id, &args.to_string())
            })?
            .map_err(plugin_error)?;
        parse(&text)
    }

    pub fn handle_event(&self, topic: &str, event: &Value) -> Result<()> {
        self.call("handle-event", |b, s| {
            b.devforge_platform_plugin()
                .call_handle_event(s, topic, &event.to_string())
        })
    }

    pub fn call_extension(
        &self,
        implementation: &str,
        method: &str,
        args: &Value,
    ) -> Result<Value> {
        let text = self
            .call("call-extension", |b, s| {
                b.devforge_platform_plugin().call_call_extension(
                    s,
                    implementation,
                    method,
                    &args.to_string(),
                )
            })?
            .map_err(plugin_error)?;
        parse(&text)
    }

    pub fn export_state(&self) -> Result<Option<Value>> {
        self.call("export-state", |b, s| {
            b.devforge_platform_plugin().call_export_state(s)
        })?
        .map(|text| parse(&text))
        .transpose()
    }

    pub fn import_state(&self, state: &Value) -> Result<()> {
        self.call("import-state", |b, s| {
            b.devforge_platform_plugin()
                .call_import_state(s, &state.to_string())
        })?
        .map_err(plugin_error)
    }
}

#[cfg(test)]
#[path = "instance_test.rs"]
mod tests;
