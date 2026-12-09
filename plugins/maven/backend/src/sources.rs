//! Sources jars the JVM repository plugin found or downloaded for a project's libraries.
//!
//! The tool window's "Download sources" asks the service
//! `devforge:jvm-repository/artifacts@1.0.0` (`sources`, with `download`) for the libraries
//! that have none; the paths it answers are kept in the plugin's data folder (`sources.json`,
//! by coordinates) and attached to the libraries of every import after that, so importing never
//! waits for the service.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use serde_json::{Value, json};

use crate::import::file_url;

/// The JVM repository plugin's service.
pub const INTERFACE: &str = "devforge:jvm-repository/artifacts@1.0.0";

/// Sources jars by coordinates (`group:artifact:version`).
pub type Known = BTreeMap<String, PathBuf>;

fn file(data: &Path) -> PathBuf {
    data.join("sources.json")
}

/// The sources jars kept so far.
pub fn load(data: &Path) -> Known {
    std::fs::read_to_string(file(data))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// Adds `found` to the kept sources jars.
pub fn remember(data: &Path, found: Known) -> Result<()> {
    let mut known = load(data);
    known.extend(found);
    let failed =
        |e: std::io::Error| Error::new("maven.sources-unsaved").with("reason", e.to_string());
    std::fs::create_dir_all(data).map_err(failed)?;
    let text =
        serde_json::to_string_pretty(&known).map_err(|e| failed(std::io::Error::other(e)))?;
    std::fs::write(file(data), text).map_err(failed)
}

/// The coordinates of a library without a classifier: `group:artifact:version`.
fn plain(coordinates: &str) -> Option<(&str, &str, &str)> {
    let mut parts = coordinates.split(':');
    let found = (parts.next()?, parts.next()?, parts.next()?);
    parts.next().is_none().then_some(found)
}

/// The libraries of `model` that have no sources, as the service's `artifacts`.
pub fn missing(model: &Value) -> Vec<Value> {
    model["libraries"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, library)| library["sources"].is_null() && !library["classes"].is_null())
        .filter_map(|(_, library)| plain(library["coordinates"].as_str()?))
        .map(|(group, artifact, version)| {
            json!({ "group": group, "artifact": artifact, "version": version })
        })
        .collect()
}

/// Gives the libraries of `model` without sources those `known` has, while their files are
/// there.
pub fn attach(model: &mut Value, known: &Known) {
    if known.is_empty() {
        return;
    }
    let Some(libraries) = model["libraries"].as_object_mut() else {
        return;
    };
    for library in libraries.values_mut() {
        if !library["sources"].is_null() {
            continue;
        }
        let Some(path) = library["coordinates"]
            .as_str()
            .and_then(|coordinates| known.get(coordinates))
            .filter(|path| path.is_file())
        else {
            continue;
        };
        library["sources"] = json!([file_url(path)]);
    }
}

/// What the service answered (`{sources: [{group, artifact, version, path}]}`), by coordinates;
/// those it has no sources jar for left out.
pub fn found(answer: &Value) -> Known {
    answer["sources"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let text = |name: &str| entry[name].as_str();
            let path = text("path")?;
            Some((
                format!(
                    "{}:{}:{}",
                    text("group")?,
                    text("artifact")?,
                    text("version")?
                ),
                PathBuf::from(path),
            ))
        })
        .collect()
}

#[cfg(test)]
#[path = "sources_test.rs"]
mod tests;
