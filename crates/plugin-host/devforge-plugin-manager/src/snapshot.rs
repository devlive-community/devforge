//! The installed plugins and the registry snapshot that spares reading them at every start.
//!
//! Every directory of the plugin root named after a plugin id holds one installed plugin.
//! Reading them means parsing and validating each `plugin.toml`; the result is saved as
//! `registry-snapshot.json` together with a fingerprint of the manifests (their names, sizes
//! and modification times) and of this build. A later start only computes the fingerprint and
//! loads the snapshot when it matches; anything installed, updated, removed or rolled back in
//! between changes the fingerprint and the plugins are read again.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use devforge_base::{Error, PluginId, Result};
use devforge_plugin_manifest::{Manifest, Severity, validate};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::layout::PluginDirs;
use crate::package::{MANIFEST_FILE, hex};

const SNAPSHOT_SCHEMA: u32 = 1;

/// A plugin found in the plugin directory.
#[derive(Debug, Clone, PartialEq)]
pub struct InstalledPlugin {
    pub manifest: Manifest,
    pub location: PathBuf,
}

/// What [`load_installed`] found.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct InstalledPlugins {
    pub plugins: Vec<InstalledPlugin>,
    /// Plugin directories that could not be used.
    pub problems: Vec<Error>,
    /// Whether the result came from the snapshot.
    pub from_snapshot: bool,
}

#[derive(Debug, Serialize, Deserialize)]
struct Snapshot {
    schema: u32,
    fingerprint: String,
    plugins: Vec<Manifest>,
    problems: Vec<Error>,
}

fn io_error(path: &Path, error: &io::Error) -> Error {
    Error::new("plugin.installed.io")
        .with("path", path.display().to_string())
        .with("reason", error.to_string())
}

/// The installed plugin directories, sorted by id.
fn live_dirs(dirs: &PluginDirs) -> Result<Vec<(PluginId, PathBuf)>> {
    let listing = match fs::read_dir(dirs.root()) {
        Ok(listing) => listing,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(io_error(dirs.root(), &error)),
    };
    let mut found: Vec<(PluginId, PathBuf)> = listing
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| {
            let id = PluginId::parse(&entry.file_name().to_string_lossy()).ok()?;
            Some((id, entry.path()))
        })
        .collect();
    found.sort();
    Ok(found)
}

/// Changes whenever a manifest is added, removed or rewritten, or the build changes.
fn fingerprint(live: &[(PluginId, PathBuf)]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(format!(
        "{SNAPSHOT_SCHEMA}\n{}\n",
        env!("CARGO_PKG_VERSION")
    ));
    for (id, dir) in live {
        let stamp = fs::metadata(dir.join(MANIFEST_FILE)).map_or_else(
            |_| "missing".to_string(),
            |meta| {
                let modified = meta
                    .modified()
                    .ok()
                    .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                    .map_or(0, |since| since.as_nanos());
                format!("{} {modified}", meta.len())
            },
        );
        hasher.update(format!("{id} {stamp}\n"));
    }
    hex(&hasher.finalize())
}

fn read_plugin(id: &PluginId, dir: &Path) -> Result<Manifest> {
    let path = dir.join(MANIFEST_FILE);
    let text = fs::read_to_string(&path).map_err(|e| io_error(&path, &e))?;
    let invalid = || {
        Error::new("plugin.installed.invalid")
            .with("plugin", id.as_str())
            .with("path", dir.display().to_string())
    };
    let manifest = Manifest::parse(&text).map_err(|e| invalid().caused_by(e))?;
    if let Some(problem) = validate(&manifest)
        .into_iter()
        .find(|d| d.severity == Severity::Error)
    {
        return Err(invalid().caused_by(problem.problem));
    }
    if manifest.id() != id {
        return Err(Error::new("plugin.installed.id-mismatch")
            .with("plugin", id.as_str())
            .with("found", manifest.id().as_str()));
    }
    Ok(manifest)
}

/// Reads every installed plugin from its directory.
pub fn scan_installed(dirs: &PluginDirs) -> Result<InstalledPlugins> {
    let mut found = InstalledPlugins::default();
    for (id, dir) in live_dirs(dirs)? {
        match read_plugin(&id, &dir) {
            Ok(manifest) => found.plugins.push(InstalledPlugin {
                manifest,
                location: dir,
            }),
            Err(problem) => found.problems.push(problem),
        }
    }
    Ok(found)
}

fn read_snapshot(path: &Path, fingerprint: &str) -> Option<Snapshot> {
    let bytes = fs::read(path).ok()?;
    let snapshot: Snapshot = serde_json::from_slice(&bytes)
        .inspect_err(|e| tracing::warn!(reason = %e, "ignoring an unreadable registry snapshot"))
        .ok()?;
    (snapshot.schema == SNAPSHOT_SCHEMA && snapshot.fingerprint == fingerprint).then_some(snapshot)
}

fn write_snapshot(path: &Path, snapshot: &Snapshot) -> Result<()> {
    let bytes = serde_json::to_vec(snapshot).map_err(|e| {
        Error::new("plugin.installed.snapshot-failed").with("reason", e.to_string())
    })?;
    let temp = path.with_extension("json.tmp");
    fs::write(&temp, bytes).map_err(|e| io_error(&temp, &e))?;
    fs::rename(&temp, path).map_err(|e| io_error(path, &e))
}

/// The installed plugins, from the snapshot when it is current, otherwise read from their
/// directories (and the snapshot rewritten). A snapshot that cannot be written is only
/// logged: the next start reads the directories again.
pub fn load_installed(dirs: &PluginDirs) -> Result<InstalledPlugins> {
    let live = live_dirs(dirs)?;
    let fingerprint = fingerprint(&live);
    let path = dirs.snapshot();
    if let Some(snapshot) = read_snapshot(&path, &fingerprint) {
        let locations: BTreeMap<&PluginId, &PathBuf> =
            live.iter().map(|(id, dir)| (id, dir)).collect();
        let plugins: Option<Vec<InstalledPlugin>> = snapshot
            .plugins
            .into_iter()
            .map(|manifest| {
                let location = (*locations.get(manifest.id())?).clone();
                Some(InstalledPlugin { manifest, location })
            })
            .collect();
        if let Some(plugins) = plugins {
            return Ok(InstalledPlugins {
                plugins,
                problems: snapshot.problems,
                from_snapshot: true,
            });
        }
    }
    let found = scan_installed(dirs)?;
    let snapshot = Snapshot {
        schema: SNAPSHOT_SCHEMA,
        fingerprint,
        plugins: found.plugins.iter().map(|p| p.manifest.clone()).collect(),
        problems: found.problems.clone(),
    };
    if live.is_empty() {
        return Ok(found);
    }
    if let Err(error) = write_snapshot(&path, &snapshot) {
        tracing::warn!(code = error.code(), "could not write the registry snapshot");
    }
    Ok(found)
}

/// Drops the snapshot, so the next start reads every plugin directory.
pub fn invalidate_snapshot(dirs: &PluginDirs) -> Result<()> {
    let path = dirs.snapshot();
    match fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(io_error(&path, &error)),
    }
}

#[cfg(test)]
#[path = "snapshot_test.rs"]
mod tests;
