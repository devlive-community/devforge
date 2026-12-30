//! The service other plugins use: `devforge:jvm-bridge/sidecar@1.0.0`, implementation
//! `sidecar`. A plugin that depends on this one runs its own Java code (a `BridgeService` in its
//! own jars, see the sidecar) on the plugin's Java runtime:
//!
//! - `call` (`{purpose, classpath, exports?, method, params?, timeoutMs?, key?, project?}`): calls `method` of a
//!   sidecar for the caller's `purpose`, started with the caller's jars (`classpath`, paths
//!   relative to the caller's install folder) and kept for later calls. `exports` names the
//!   JDK's own packages the jars use, as `module/package`. The runtime is
//!   installed first when there is none (as the task `runtime`). `timeoutMs` bounds the call
//!   ([`DEFAULT_TIMEOUT`] when not given); `key` names it for `cancel`. While a call with a key
//!   runs, what the service tells about it (`$/log {level, text}` lines among it) reaches the
//!   caller as the event `platform.service.note` with `{key, method, data}`; so does what the call
//!   waits for before, as `$/say {text, params}` (texts of this plugin). A caller whose task has
//!   the same key shows all of it there with `Host::task_note`. `project` (the project it is
//!   for, or a file in it) says in which windows the user is asked which runtime to use.
//! - `cancel` (`{key}`): stops the caller's call `key`, which then fails with `task.cancelled`.
//!
//!
//! And `devforge:jvm-bridge/runtime@1.0.0`, implementation `runtime`, for plugins that start
//! Java programs of their own on the same runtime:
//!
//! - `get` (`{key?, project?}`, as for `call`): the runtime (`{name, version, home, java}`), installed first when there is
//!   none (as the task `runtime`).
//!
//! Errors: `bridge.classpath-invalid` (`path`) for a jar outside the caller's folder or not
//! there, `bridge.export-invalid` (`export`), `bridge.service-method` (`method`) for another method, and the sidecar's.

use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use devforge_base::{Error, Result};
use serde::Deserialize;
use serde_json::Value;

/// The interface's name in `plugin.toml`.
pub const INTERFACE: &str = "devforge:jvm-bridge/sidecar@1.0.0";
/// The implementation's name in `plugin.toml`.
pub const IMPLEMENTATION: &str = "sidecar";
/// The runtime interface's implementation in `plugin.toml`.
pub const RUNTIME_IMPLEMENTATION: &str = "runtime";
/// How long a call may take when it does not say.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(120);

/// What `call` is asked.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CallArgs {
    pub purpose: String,
    pub classpath: Vec<String>,
    #[serde(default)]
    pub exports: Vec<String>,
    pub method: String,
    #[serde(default)]
    pub params: Value,
    #[serde(default)]
    pub timeout_ms: Option<u64>,
    #[serde(default)]
    pub key: Option<String>,
    #[serde(default)]
    pub project: Option<PathBuf>,
}

/// What `get` is asked.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct GetArgs {
    pub key: Option<String>,
    pub project: Option<PathBuf>,
}

impl CallArgs {
    pub fn timeout(&self) -> Duration {
        self.timeout_ms
            .map_or(DEFAULT_TIMEOUT, Duration::from_millis)
    }
}

/// What `cancel` is asked.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CancelArgs {
    pub key: String,
}

pub fn parse<T: serde::de::DeserializeOwned>(args: Value) -> Result<T> {
    serde_json::from_value(args)
        .map_err(|error| Error::new("plugin.params.invalid").with("reason", error.to_string()))
}

/// The jars `entries` name inside `dir`, the caller's folder: each a relative path without
/// `..` to a file that is there.
pub fn classpath(dir: &Path, entries: &[String]) -> Result<Vec<PathBuf>> {
    entries
        .iter()
        .map(|entry| {
            let relative = Path::new(entry);
            let plain = !entry.is_empty()
                && relative
                    .components()
                    .all(|part| matches!(part, Component::Normal(_)));
            let path = dir.join(relative);
            if plain && path.is_file() {
                Ok(path)
            } else {
                Err(Error::new("bridge.classpath-invalid").with("path", entry.as_str()))
            }
        })
        .collect()
}

/// The JVM options that open the JDK's packages `exports` names (`module/package`) to the jars.
pub fn exports(exports: &[String]) -> Result<Vec<String>> {
    exports
        .iter()
        .map(|export| {
            let name = |part: &str| {
                part.split('.').all(|word| {
                    !word.is_empty() && word.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                })
            };
            match export.split_once('/') {
                Some((module, package)) if name(module) && name(package) => {
                    Ok(format!("--add-exports={export}=ALL-UNNAMED"))
                }
                _ => Err(Error::new("bridge.export-invalid").with("export", export.as_str())),
            }
        })
        .collect()
}

/// The pool's name for a caller's purpose, so callers never share a sidecar.
pub fn purpose_of(caller: &str, purpose: &str) -> String {
    format!("{caller}/{purpose}")
}

#[cfg(test)]
#[path = "service_test.rs"]
mod tests;
