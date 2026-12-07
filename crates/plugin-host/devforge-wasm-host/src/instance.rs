//! Compiling components and running plugin instances.

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, MutexGuard};

use devforge_base::{Error, PluginId, Result};
use serde_json::Value;
use wasmtime::component::{Component, HasSelf, Linker, ResourceTable};
use wasmtime::{Config, Engine, Store, Trap};
use wasmtime_wasi::WasiCtxBuilder;

use crate::api::HostApi;
use crate::bindings::PluginWorld;
use crate::host::{HostState, plugin_error};
use crate::limits::{self, Budget, Exceeded, Limiter, Limits};
use crate::permission::Guard;
use devforge_plugin_manifest::Capabilities;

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
        config.consume_fuel(true);
        config.epoch_interruption(true);
        let engine = Engine::new(&config).map_err(|e| engine_error("wasm.engine.failed", &e))?;
        limits::start_ticker(engine.weak())
            .map_err(|e| Error::new("wasm.engine.failed").with("reason", e.to_string()))?;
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

    /// Instantiates `component` for `plugin` under `limits`, reaching only what `capabilities`
    /// cover. The instance is not activated yet; instantiation itself runs under the default
    /// call budget of `limits`.
    pub fn instantiate(
        &self,
        plugin: PluginId,
        component: &Component,
        api: Arc<dyn HostApi>,
        limits: Limits,
        capabilities: Capabilities,
    ) -> Result<WasmPlugin> {
        let state = HostState {
            plugin: plugin.clone(),
            api,
            cancelled: Arc::new(AtomicBool::new(false)),
            wasi: WasiCtxBuilder::new().build(),
            table: ResourceTable::new(),
            limiter: Limiter::new(&limits),
            guard: Guard::new(capabilities),
        };
        let mut store = Store::new(&self.engine, state);
        store.limiter(|state| &mut state.limiter);
        store.epoch_deadline_trap();
        arm(&mut store, limits.call)?;
        let bindings =
            PluginWorld::instantiate(&mut store, component, &self.linker).map_err(|e| {
                limit_error(&mut store, &e, limits.call, &limits)
                    .unwrap_or_else(|| engine_error("wasm.instantiate.failed", &e))
                    .with("plugin", plugin.as_str())
            })?;
        Ok(WasmPlugin {
            plugin,
            limits,
            inner: Mutex::new(Inner {
                store,
                bindings,
                poisoned: false,
                violations: 0,
            }),
        })
    }
}

/// Sets the fuel and the epoch deadline of the next call.
fn arm(store: &mut Store<HostState>, budget: Budget) -> Result<()> {
    store
        .set_fuel(budget.fuel())
        .map_err(|e| engine_error("wasm.engine.failed", &e))?;
    store.set_epoch_deadline(budget.ticks());
    Ok(())
}

/// Maps a call failure caused by a resource limit to its error, if it was one.
fn limit_error(
    store: &mut Store<HostState>,
    error: &wasmtime::Error,
    budget: Budget,
    limits: &Limits,
) -> Option<Error> {
    match store.data_mut().limiter.exceeded.take() {
        Some(Exceeded::Memory) => {
            return Some(
                Error::new("wasm.limit.memory").with("limit", limits.memory_bytes.to_string()),
            );
        }
        Some(Exceeded::Tables) => {
            return Some(
                Error::new("wasm.limit.tables").with("limit", limits.table_elements.to_string()),
            );
        }
        None => {}
    }
    match error.downcast_ref::<Trap>()? {
        Trap::Interrupt => Some(
            Error::new("wasm.limit.deadline")
                .with("millis", budget.deadline.as_millis().to_string()),
        ),
        Trap::OutOfFuel => {
            Some(Error::new("wasm.limit.fuel").with("fuel", budget.fuel().to_string()))
        }
        _ => None,
    }
}

struct Inner {
    store: Store<HostState>,
    bindings: PluginWorld,
    /// A trap leaves the instance in an unknown state; it refuses further calls.
    poisoned: bool,
    /// Calls stopped by a resource limit.
    violations: u32,
}

/// One running plugin instance. Calls are serialized; each runs under a [`Budget`].
///
/// A call that exceeds its deadline, fuel or the memory limit is interrupted, counts as a
/// violation and poisons the instance like any other trap.
pub struct WasmPlugin {
    plugin: PluginId,
    limits: Limits,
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

    pub fn limits(&self) -> &Limits {
        &self.limits
    }

    pub fn is_poisoned(&self) -> bool {
        self.lock().poisoned
    }

    /// Number of calls stopped by a resource limit.
    pub fn violations(&self) -> u32 {
        self.lock().violations
    }

    /// Runs one export call under the default budget.
    fn call<T>(
        &self,
        export: &'static str,
        f: impl FnOnce(&PluginWorld, &mut Store<HostState>) -> wasmtime::Result<T>,
    ) -> Result<T> {
        self.call_within(self.limits.call, export, f)
    }

    /// Runs one export call under `budget`. Traps poison the instance and become `wasm.trap`;
    /// exceeded limits become `wasm.limit.*` and also count as a violation.
    fn call_within<T>(
        &self,
        budget: Budget,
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
        arm(store, budget)?;
        match f(bindings, store) {
            Ok(value) => Ok(value),
            Err(error) => {
                let limit = limit_error(store, &error, budget, &self.limits);
                inner.poisoned = true;
                if limit.is_some() {
                    inner.violations += 1;
                }
                Err(limit
                    .unwrap_or_else(|| engine_error("wasm.trap", &error))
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
        self.call_extension_within(self.limits.call, implementation, method, args)
    }

    /// Calls an extension under `budget`, e.g. [`Budget::INTERACTIVE`] for completion.
    pub fn call_extension_within(
        &self,
        budget: Budget,
        implementation: &str,
        method: &str,
        args: &Value,
    ) -> Result<Value> {
        let text = self
            .call_within(budget, "call-extension", |b, s| {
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
