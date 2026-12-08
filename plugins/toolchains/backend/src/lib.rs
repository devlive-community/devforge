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
//! - `toolchains/find {requirement}` → the best `Toolchain` for it on this machine, or `null`;
//! - `toolchains/detect {kind?}` → asks every provider (of `kind`) what it finds on this machine
//!   and records it: `{found, added, updated, problems: [{plugin, id?, error: {code, params}}]}`;
//! - `toolchains/remoteOptions {kind}` → what each provider of `kind` offers for download, to
//!   choose from: `{providers: [{plugin, id, options}], problems}`;
//! - `toolchains/listRemote {kind, query?}` → the packages the providers of `kind` offer for the
//!   provider's `query`: `{packages: [{provider: {plugin, id}, ..}], problems}`;
//! - `toolchains/resolve {provider: {plugin, id?}, package}` → where that provider downloads
//!   `package` from and how it is checked.
//!
//! Providers are other plugins: they contribute to [`PROVIDER_POINT`] an extension with code
//! (`impl`) and the `kind` it provides, and answer `detect` with `{toolchains: [Toolchain]}`,
//! `remoteOptions`, `listRemote` (with the query) with `{packages}`, and `resolve` (`{id}`).
//! What their options, queries and packages hold is theirs to define.
//!
//! Every change is announced to the plugin's UI modules in all windows as
//! [`CHANGED`] (`{kind}`). Errors: those of [`model`] and [`registry`], and
//! `toolchains.no-data` when the IDE gave the plugin no data folder.

pub mod model;
pub mod registry;

use std::path::PathBuf;

use devforge_base::{Error, Result};
use devforge_process_sdk::{Host, Plugin, UiCaller};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::model::{Arch, Toolchain, ToolchainId, ToolchainKind, ToolchainRequirement};
use crate::registry::Registry;

/// The topic the plugin's UI modules get when toolchains change (`{kind}`).
pub const CHANGED: &str = "toolchains.changed";
/// The extension point toolchain providers contribute to.
pub const PROVIDER_POINT: &str = "org.devlive.devforge.toolchains.provider";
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
struct Detected {
    toolchains: Vec<Value>,
}

/// What the providers answered, each with who it was (`{plugin, id}`), and the problems the
/// others had.
type Asked = (Vec<(Value, Value)>, Vec<Value>);

/// What `toolchains/detect` did.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Detection {
    found: usize,
    added: usize,
    updated: usize,
    problems: Vec<Value>,
}

#[derive(Debug, Deserialize)]
struct RemoteParams {
    kind: ToolchainKind,
    #[serde(default)]
    query: Value,
}

#[derive(Debug, Deserialize)]
struct ProviderRef {
    plugin: String,
    #[serde(default)]
    id: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ResolveParams {
    provider: ProviderRef,
    package: String,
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

    /// Calls `method` of every provider of `kind`: each answer, or the problem it had.
    fn ask_providers(
        host: &Host,
        kind: &ToolchainKind,
        method: &str,
        args: &Value,
    ) -> Result<Asked> {
        let mut answers = Vec::new();
        let mut problems = Vec::new();
        for provider in host
            .extensions(PROVIDER_POINT)?
            .iter()
            .filter(|p| p.callable)
        {
            if provider.data.get("kind").and_then(Value::as_str) != Some(kind.as_str()) {
                continue;
            }
            let who = json!({ "plugin": provider.plugin, "id": provider.id });
            match host.call_extension(
                PROVIDER_POINT,
                &provider.plugin,
                provider.id.as_deref(),
                method,
                args.clone(),
            ) {
                Ok(answer) => answers.push((who, answer)),
                Err(error) => problems.push(json!({
                    "plugin": provider.plugin,
                    "id": provider.id,
                    "error": { "code": error.code(), "params": error.params() },
                })),
            }
        }
        Ok((answers, problems))
    }

    /// What each provider of `kind` offers for download, to choose from.
    fn remote_options(host: &Host, kind: &ToolchainKind) -> Result<Value> {
        let (answers, problems) = Self::ask_providers(host, kind, "remoteOptions", &json!({}))?;
        let providers: Vec<Value> = answers
            .into_iter()
            .map(|(who, options)| {
                json!({ "plugin": who["plugin"], "id": who["id"], "options": options })
            })
            .collect();
        Ok(json!({ "providers": providers, "problems": problems }))
    }

    /// The packages the providers of `kind` offer for `query`, each saying its provider.
    fn list_remote(host: &Host, kind: &ToolchainKind, query: &Value) -> Result<Value> {
        let (answers, mut problems) = Self::ask_providers(host, kind, "listRemote", query)?;
        let mut packages = Vec::new();
        for (who, answer) in answers {
            match answer.get("packages") {
                Some(Value::Array(list)) => {
                    packages.extend(list.iter().cloned().map(|mut package| {
                        if let Value::Object(fields) = &mut package {
                            fields.insert("provider".into(), who.clone());
                        }
                        package
                    }));
                }
                _ => problems.push(json!({
                    "plugin": who["plugin"],
                    "id": who["id"],
                    "error": { "code": "toolchains.provider-invalid", "params": {} },
                })),
            }
        }
        Ok(json!({ "packages": packages, "problems": problems }))
    }

    /// Asks the providers of `kind` (all when `None`) what they find and records it.
    fn detect(&mut self, host: &Host, kind: Option<&ToolchainKind>) -> Result<Detection> {
        let mut detection = Detection::default();
        let mut changed = std::collections::BTreeSet::new();
        let providers = host.extensions(PROVIDER_POINT)?;
        for provider in providers.iter().filter(|p| p.callable) {
            let provides = provider.data.get("kind").and_then(Value::as_str);
            if kind.is_some_and(|kind| provides != Some(kind.as_str())) {
                continue;
            }
            let problem = |error: &Error| {
                json!({
                    "plugin": provider.plugin,
                    "id": provider.id,
                    "error": { "code": error.code(), "params": error.params() },
                })
            };
            let answer = host
                .call_extension(
                    PROVIDER_POINT,
                    &provider.plugin,
                    provider.id.as_deref(),
                    "detect",
                    json!({}),
                )
                .and_then(parse::<Detected>);
            let found = match answer {
                Ok(found) => found.toolchains,
                Err(error) => {
                    detection.problems.push(problem(&error));
                    continue;
                }
            };
            for toolchain in found {
                detection.found += 1;
                let added = parse::<Toolchain>(toolchain).and_then(|toolchain| {
                    let kind = toolchain.kind.clone();
                    self.registry()?.add(toolchain).map(|added| (kind, added))
                });
                match added {
                    Ok((kind, added)) => {
                        if added.updated {
                            detection.updated += 1;
                        } else {
                            detection.added += 1;
                        }
                        changed.insert(kind);
                    }
                    Err(error) => detection.problems.push(problem(&error)),
                }
            }
        }
        for kind in &changed {
            Self::changed(host, kind);
        }
        Ok(detection)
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
            "toolchains/remoteOptions" => {
                let RemoteParams { kind, .. } = parse(params)?;
                Self::remote_options(host, &kind)
            }
            "toolchains/listRemote" => {
                let RemoteParams { kind, query } = parse(params)?;
                Self::list_remote(host, &kind, &query)
            }
            "toolchains/resolve" => {
                let ResolveParams { provider, package } = parse(params)?;
                host.call_extension(
                    PROVIDER_POINT,
                    &provider.plugin,
                    provider.id.as_deref(),
                    "resolve",
                    json!({ "id": package }),
                )
            }
            "toolchains/detect" => {
                let KindParams { kind } = parse(params)?;
                to_value(self.detect(host, kind.as_ref())?)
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
