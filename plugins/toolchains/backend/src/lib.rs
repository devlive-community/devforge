//! The toolchains plugin's code: the JDKs, build tools and runtimes known on this machine, and
//! which one a project gets.
//!
//! The registry lives in the plugin's own data folder (`DEVFORGE_PLUGIN_DATA`), in
//! `toolchains.db`. The plugin's UI modules reach it through these requests:
//!
//! - `toolchains/list {kind?}` → `[Entry]`, each toolchain with `missing` and `default`;
//! - `toolchains/get {id}` → `Toolchain` or `null`;
//! - `toolchains/add {toolchain}` → `{id, updated, replaced}`;
//! - `toolchains/remove {id}`, `toolchains/setDefault {id}`;
//! - `toolchains/find {requirement}` → the best `Toolchain` for it on this machine, or `null`.
//!
//! Every change is announced to the plugin's UI modules in all windows as
//! [`CHANGED`] (`{kind}`). Errors: those of [`model`] and [`registry`], and
//! `toolchains.no-data` when the IDE gave the plugin no data folder.

pub mod model;
pub mod registry;

use std::path::PathBuf;

use devforge_base::{Error, Result};
use devforge_process_sdk::{Host, Plugin, UiCaller};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::model::{Arch, Toolchain, ToolchainId, ToolchainKind, ToolchainRequirement};
use crate::registry::Registry;

/// The topic the plugin's UI modules get when toolchains change (`{kind}`).
pub const CHANGED: &str = "toolchains.changed";
/// The registry's file in the plugin's data folder.
pub const DATABASE: &str = "toolchains.db";

/// The toolchains plugin as the IDE runs it.
#[derive(Debug, Default)]
pub struct ToolchainsPlugin {
    data: Option<PathBuf>,
    registry: Option<Registry>,
}

#[derive(Debug, Deserialize)]
struct KindParams {
    #[serde(default)]
    kind: Option<ToolchainKind>,
}

#[derive(Debug, Deserialize)]
struct IdParams {
    id: String,
}

#[derive(Debug, Deserialize)]
struct AddParams {
    toolchain: Toolchain,
}

#[derive(Debug, Deserialize)]
struct FindParams {
    requirement: ToolchainRequirement,
}

fn parse<T: DeserializeOwned>(params: Value) -> Result<T> {
    serde_json::from_value(params)
        .map_err(|error| Error::new("plugin.params.invalid").with("reason", error.to_string()))
}

fn to_value(value: impl serde::Serialize) -> Result<Value> {
    serde_json::to_value(value)
        .map_err(|error| Error::new("plugin.result.invalid").with("reason", error.to_string()))
}

impl ToolchainsPlugin {
    /// The plugin keeping its registry in the data folder the IDE names.
    pub fn new() -> Self {
        Self::with_data(std::env::var_os("DEVFORGE_PLUGIN_DATA").map(PathBuf::from))
    }

    /// The plugin keeping its registry in `data`.
    pub fn with_data(data: Option<PathBuf>) -> Self {
        Self {
            data,
            registry: None,
        }
    }

    fn registry(&mut self) -> Result<&Registry> {
        if self.registry.is_none() {
            let data = self
                .data
                .as_ref()
                .ok_or_else(|| Error::new("toolchains.no-data"))?;
            self.registry = Some(Registry::open(&data.join(DATABASE))?);
        }
        Ok(self.registry.as_ref().expect("opened above"))
    }

    fn changed(host: &Host, kind: &ToolchainKind) {
        // Only the UI listens; a closed connection is noticed elsewhere.
        let _ = host.emit(None, CHANGED, json!({ "kind": kind }));
    }

    /// Handles one request of the plugin's UI.
    fn handle(&mut self, host: &Host, method: &str, params: Value) -> Result<Value> {
        match method {
            "toolchains/list" => {
                let KindParams { kind } = parse(params)?;
                to_value(self.registry()?.list(kind.as_ref())?)
            }
            "toolchains/get" => {
                let IdParams { id } = parse(params)?;
                to_value(self.registry()?.get(&ToolchainId::parse(&id)?)?)
            }
            "toolchains/add" => {
                let AddParams { toolchain } = parse(params)?;
                let kind = toolchain.kind.clone();
                let added = self.registry()?.add(toolchain)?;
                Self::changed(host, &kind);
                to_value(added)
            }
            "toolchains/remove" => {
                let IdParams { id } = parse(params)?;
                let id = ToolchainId::parse(&id)?;
                let registry = self.registry()?;
                let kind = registry.get(&id)?.map(|toolchain| toolchain.kind);
                registry.remove(&id)?;
                if let Some(kind) = kind {
                    Self::changed(host, &kind);
                }
                Ok(Value::Null)
            }
            "toolchains/setDefault" => {
                let IdParams { id } = parse(params)?;
                let id = ToolchainId::parse(&id)?;
                let registry = self.registry()?;
                registry.set_default(&id)?;
                if let Some(toolchain) = registry.get(&id)? {
                    Self::changed(host, &toolchain.kind);
                }
                Ok(Value::Null)
            }
            "toolchains/find" => {
                let FindParams { requirement } = parse(params)?;
                to_value(self.registry()?.find(&requirement, Arch::host())?)
            }
            _ => Err(Error::new("plugin.ui-request.unsupported").with("method", method)),
        }
    }
}

impl Plugin for ToolchainsPlugin {
    fn deactivate(&mut self, _host: &Host) -> Result<()> {
        self.registry = None;
        Ok(())
    }

    fn ui_request(
        &mut self,
        host: &Host,
        _caller: &UiCaller,
        method: &str,
        params: Value,
    ) -> Result<Value> {
        self.handle(host, method, params)
    }
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
