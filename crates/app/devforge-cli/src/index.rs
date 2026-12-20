//! `devforge-cli index build <kind> <input>`: builds the shared index bundle of a library (a
//! JDK, …) ahead of time, to serve from a shared index server or to copy into the IDE's shared
//! index folder.
//!
//! The installed plugin contributing `kind` to [`SHARED_INDEX_POINT`] builds it:
//!
//! ```toml
//! [[extensions."org.devlive.devforge.platform.sharedIndex"]]
//! kind = "jdk"
//! impl = "stubs"
//! ```
//!
//! The plugin's process is started and its `buildShared` called with `{kind, input, dir,
//! versions}`: `versions` are those of the indexes it computes (its contributions to the stub
//! index point), as the IDE gives them, so the bundle mounts there. It answers `{key, path,
//! files}`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use devforge_base::{Error, Result};
use devforge_plugin_manager::{InstalledPlugin, PluginDirs, scan_installed};
use devforge_process_host::{LaunchSpec, NoHost, ProcessPlugin};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The point plugins building shared indexes contribute to.
pub const SHARED_INDEX_POINT: &str = "org.devlive.devforge.platform.sharedIndex";
/// The point of the indexes plugin code computes, whose versions a bundle holds.
pub const STUB_INDEX_POINT: &str = "org.devlive.devforge.platform.stubIndex";
/// The longest a build may take.
const BUILD_TIMEOUT: Duration = Duration::from_secs(60 * 60);

/// What a build gave.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Built {
    pub key: String,
    pub path: PathBuf,
    pub files: u64,
}

/// A plugin that builds `kind`, and the implementation that does.
#[derive(Debug, Clone)]
pub struct Builder<'a> {
    pub plugin: &'a InstalledPlugin,
    pub implementation: String,
}

#[derive(Debug, Deserialize)]
struct SharedPayload {
    kind: String,
    #[serde(rename = "impl")]
    implementation: String,
}

#[derive(Debug, Deserialize)]
struct StubPayload {
    version: u32,
    #[serde(default)]
    indexes: Vec<String>,
}

/// The plugin of `plugins` that builds `kind`; `index.shared.no-builder` when none does.
pub fn builder<'a>(plugins: &'a [InstalledPlugin], kind: &str) -> Result<Builder<'a>> {
    for plugin in plugins {
        for payload in plugin
            .manifest
            .extensions
            .get(SHARED_INDEX_POINT)
            .into_iter()
            .flatten()
        {
            if let Ok(found) = serde_json::from_value::<SharedPayload>(payload.clone())
                && found.kind == kind
            {
                return Ok(Builder {
                    plugin,
                    implementation: found.implementation,
                });
            }
        }
    }
    Err(Error::new("index.shared.no-builder").with("kind", kind))
}

/// The ids and versions of the indexes `plugin` computes, as the IDE gives them.
pub fn versions(plugin: &InstalledPlugin) -> BTreeMap<String, u32> {
    let mut versions = BTreeMap::new();
    for payload in plugin
        .manifest
        .extensions
        .get(STUB_INDEX_POINT)
        .into_iter()
        .flatten()
    {
        let Ok(parsed) = serde_json::from_value::<StubPayload>(payload.clone()) else {
            continue;
        };
        let version = devforge_index::contribution_version(
            parsed.version,
            &serde_json::to_vec(payload).unwrap_or_default(),
        );
        for id in parsed.indexes {
            versions.insert(id, version);
        }
    }
    versions
}

/// The arguments of `buildShared`.
pub fn build_args(kind: &str, input: &Path, dir: &Path, versions: &BTreeMap<String, u32>) -> Value {
    json!({ "kind": kind, "input": input, "dir": dir, "versions": versions })
}

/// Builds the bundle of `kind` for `input` into `dir`, with the plugins installed in `roots`;
/// `call` runs the builder's `buildShared` (see [`call_plugin`]).
pub fn build(
    roots: &[PathBuf],
    kind: &str,
    input: &Path,
    dir: &Path,
    call: &dyn Fn(&Builder<'_>, &Value) -> Result<Value>,
) -> Result<Built> {
    let mut plugins = Vec::new();
    for root in roots {
        // Absolute, so that the plugins' programs start from anywhere.
        let root = std::path::absolute(root).map_err(|e| io_error(root, &e))?;
        let found = scan_installed(&PluginDirs::new(root))?;
        plugins.extend(found.plugins);
    }
    let builder = builder(&plugins, kind)?;
    let input = std::path::absolute(input).map_err(|e| io_error(input, &e))?;
    std::fs::create_dir_all(dir).map_err(|e| io_error(dir, &e))?;
    let dir = std::path::absolute(dir).map_err(|e| io_error(dir, &e))?;
    let args = build_args(kind, &input, &dir, &versions(builder.plugin));
    let answer = call(&builder, &args)?;
    serde_json::from_value(answer)
        .map_err(|e| Error::new("index.shared.answer-invalid").with("reason", e.to_string()))
}

/// Starts the builder's process, calls its `buildShared` with `args` and stops it.
pub fn call_plugin(builder: &Builder<'_>, args: &Value) -> Result<Value> {
    let spec = LaunchSpec::from_manifest(&builder.plugin.manifest, &builder.plugin.location)?;
    let process = ProcessPlugin::launch(&spec, Arc::new(NoHost))?;
    process.activate()?;
    let answer =
        process.call_extension_within(&builder.implementation, "buildShared", args, BUILD_TIMEOUT);
    process.shutdown();
    answer
}

fn io_error(path: &Path, error: &std::io::Error) -> Error {
    Error::new("cli.io")
        .with("path", path.display().to_string())
        .with("reason", error.to_string())
}

#[cfg(test)]
#[path = "index_test.rs"]
mod tests;
