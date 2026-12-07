//! Rules `layer-deps`, `plugin-isolation` and `plugin-independence`, checked over the cargo
//! dependency graph.
//!
//! Layers (low to high): base → platform → lang → plugin-host → plugins → app.
//! A crate may depend on crates of its own or a lower layer. A plugin crate may only reach
//! into another plugin through that plugin's public `*-api` crate. No crate outside
//! `plugins/` may depend on a plugin's crate: plugins are packaged and installed on their own,
//! and the application only offers capabilities.

use std::path::{Path, PathBuf};
use std::process::Command;

use super::Violation;

pub const LAYER_RULE: &str = "layer-deps";
pub const ISOLATION_RULE: &str = "plugin-isolation";
pub const INDEPENDENCE_RULE: &str = super::plugin_independence::RULE;

const LAYERS: &[(&str, &str)] = &[
    ("crates/base/", "base"),
    ("crates/platform/", "platform"),
    ("crates/lang/", "lang"),
    ("crates/plugin-host/", "plugin-host"),
    ("plugins/", "plugins"),
    ("crates/app/", "app"),
];

/// A workspace crate, identified by name and manifest directory relative to the repository.
#[derive(Debug, Clone)]
pub struct Crate {
    pub name: String,
    pub dir: String,
}

/// A path dependency between two workspace crates.
#[derive(Debug, Clone)]
pub struct Edge {
    pub from: Crate,
    pub to: Crate,
}

/// Rank and name of the layer owning `dir`, or `None` for tooling outside the layer model.
pub fn layer_of(dir: &str) -> Option<(usize, &'static str)> {
    LAYERS
        .iter()
        .enumerate()
        .find(|(_, (prefix, _))| dir.starts_with(prefix))
        .map(|(rank, (_, name))| (rank, *name))
}

/// The plugin directory name for crates under `plugins/<name>/...`.
pub fn plugin_of(dir: &str) -> Option<&str> {
    dir.strip_prefix("plugins/")?.split('/').next()
}

pub fn check_edges(edges: &[Edge]) -> Vec<Violation> {
    let mut violations = Vec::new();
    for edge in edges {
        if plugin_of(&edge.from.dir).is_none()
            && let Some(plugin) = plugin_of(&edge.to.dir)
        {
            violations.push(violation(
                INDEPENDENCE_RULE,
                edge,
                format!(
                    "`{}` must not depend on `{}` of plugin `{plugin}`; plugins are installed on \
                     their own and only use what the platform offers",
                    edge.from.name, edge.to.name
                ),
            ));
        }
        let (Some((from_rank, from_layer)), Some((to_rank, to_layer))) =
            (layer_of(&edge.from.dir), layer_of(&edge.to.dir))
        else {
            continue;
        };
        if to_rank > from_rank {
            violations.push(violation(
                LAYER_RULE,
                edge,
                format!(
                    "`{}` ({from_layer}) must not depend on `{}` ({to_layer}), a higher layer",
                    edge.from.name, edge.to.name
                ),
            ));
        }
        if let (Some(from_plugin), Some(to_plugin)) =
            (plugin_of(&edge.from.dir), plugin_of(&edge.to.dir))
            && from_plugin != to_plugin
            && !edge.to.name.ends_with("-api")
        {
            violations.push(violation(
                ISOLATION_RULE,
                edge,
                format!(
                    "plugin `{from_plugin}` may only use the public `*-api` crate of plugin \
                     `{to_plugin}`, not `{}`",
                    edge.to.name
                ),
            ));
        }
    }
    violations
}

fn violation(rule: &'static str, edge: &Edge, message: String) -> Violation {
    Violation {
        rule,
        path: PathBuf::from(&edge.from.dir).join("Cargo.toml"),
        line: 1,
        message,
    }
}

pub fn check(root: &Path) -> Result<Vec<Violation>, String> {
    Ok(check_edges(&workspace_edges(root)?))
}

fn workspace_edges(root: &Path) -> Result<Vec<Edge>, String> {
    let output = Command::new("cargo")
        .args([
            "metadata",
            "--format-version",
            "1",
            "--no-deps",
            "--offline",
        ])
        .current_dir(root)
        .output()
        .map_err(|err| format!("failed to run cargo metadata: {err}"))?;
    if !output.status.success() {
        return Err(format!(
            "cargo metadata failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    let metadata: serde_json::Value = serde_json::from_slice(&output.stdout)
        .map_err(|err| format!("invalid cargo metadata: {err}"))?;
    let packages = metadata["packages"].as_array().cloned().unwrap_or_default();

    let crates: Vec<Crate> = packages
        .iter()
        .filter_map(|package| {
            let name = package["name"].as_str()?.to_string();
            let manifest = Path::new(package["manifest_path"].as_str()?);
            Some(Crate {
                name,
                dir: relative_dir(root, manifest.parent()?),
            })
        })
        .collect();

    let mut edges = Vec::new();
    for (package, from) in packages.iter().zip(&crates) {
        for dependency in package["dependencies"].as_array().into_iter().flatten() {
            let Some(path) = dependency["path"].as_str() else {
                continue;
            };
            let dir = relative_dir(root, Path::new(path));
            if let Some(to) = crates.iter().find(|candidate| candidate.dir == dir) {
                edges.push(Edge {
                    from: from.clone(),
                    to: to.clone(),
                });
            }
        }
    }
    Ok(edges)
}

fn relative_dir(root: &Path, dir: &Path) -> String {
    let relative = dir.strip_prefix(root).unwrap_or(dir);
    let mut text = relative.to_string_lossy().replace('\\', "/");
    if !text.is_empty() {
        text.push('/');
    }
    text
}

#[cfg(test)]
#[path = "layer_deps_test.rs"]
mod tests;
