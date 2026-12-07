//! Settings migration across plugin versions.
//!
//! A plugin's stored settings carry the layout version (`[settings] version`) they were
//! written for. Before a plugin activates, the host compares it with the manifest:
//!
//! - older: the plugin's [`migrate_settings`](super::PluginInstance::migrate_settings) converts
//!   them; when that fails the old values stay untouched (the plugin sees defaults where they
//!   do not validate) and the problem is reported, and migration is tried again next time;
//! - newer, after a downgrade or rollback: the snapshot saved when this plugin version was
//!   updated away from is restored; without one the values stay and a problem is reported;
//! - never stored: the current layout version is recorded.
//!
//! Every update saves the settings of the outgoing version as
//! `plugins/.settings/<id>@<version>.json` first, so they can be restored later. Running
//! the migration at activation rather than at update means it also happens when the update
//! was applied at a restart, or the plugin was not running.

use std::fs;

use devforge_base::{Error, PluginId, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{PluginInstance, PluginManager, lock};
use crate::layout::PluginDirs;
use crate::registry::PluginRecord;

/// A plugin's stored settings with the layout version they were written for. `values` is
/// whatever the store keeps for the plugin, typically `{"<layer>": {"<key>": value}}`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct StoredSettings {
    pub version: Option<u32>,
    pub values: Value,
}

/// Reads and replaces the settings of one plugin.
pub trait PluginSettingsStore: Send + Sync {
    fn load(&self, plugin: &PluginId) -> Result<StoredSettings>;
    fn save(&self, plugin: &PluginId, settings: &StoredSettings) -> Result<()>;
}

fn io_error(path: &std::path::Path, error: &std::io::Error) -> Error {
    Error::new("plugin.settings.io")
        .with("path", path.display().to_string())
        .with("reason", error.to_string())
}

fn write_snapshot(
    dirs: &PluginDirs,
    record: &PluginRecord,
    settings: &StoredSettings,
) -> Result<()> {
    let path = dirs.settings_snapshot(record.id(), &record.manifest.plugin.version);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| io_error(parent, &e))?;
    }
    let bytes = serde_json::to_vec_pretty(settings)
        .map_err(|e| Error::new("plugin.settings.snapshot-failed").with("reason", e.to_string()))?;
    let temp = path.with_extension("json.tmp");
    fs::write(&temp, bytes).map_err(|e| io_error(&temp, &e))?;
    fs::rename(&temp, &path).map_err(|e| io_error(&path, &e))
}

fn read_snapshot(dirs: &PluginDirs, record: &PluginRecord) -> Option<StoredSettings> {
    let path = dirs.settings_snapshot(record.id(), &record.manifest.plugin.version);
    let bytes = fs::read(&path).ok()?;
    serde_json::from_slice(&bytes)
        .inspect_err(|e| tracing::warn!(path = %path.display(), reason = %e, "ignoring an unreadable settings snapshot"))
        .ok()
}

impl PluginManager {
    /// Keeps plugin settings in `store` and migrates them across versions; snapshots go
    /// below `dirs`.
    #[must_use]
    pub fn with_settings_store(
        mut self,
        store: std::sync::Arc<dyn PluginSettingsStore>,
        dirs: PluginDirs,
    ) -> Self {
        self.settings = Some((store, dirs));
        self
    }

    /// Settings that could not be migrated or restored since the last call, for the UI.
    pub fn take_settings_problems(&self) -> Vec<Error> {
        std::mem::take(&mut *lock(&self.settings_problems))
    }

    fn settings_problem(&self, problem: Error) {
        tracing::warn!(code = problem.code(), "plugin settings were left unchanged");
        lock(&self.settings_problems).push(problem);
    }

    /// Saves the settings of the version `old` before it is replaced.
    pub(super) fn snapshot_settings(&self, old: &PluginRecord) {
        let Some((store, dirs)) = &self.settings else {
            return;
        };
        if old.manifest.settings.is_none() {
            return;
        }
        let saved = store
            .load(old.id())
            .and_then(|settings| write_snapshot(dirs, old, &settings));
        if let Err(error) = saved {
            self.settings_problem(
                Error::new("plugin.settings.snapshot-failed")
                    .with("plugin", old.id().as_str())
                    .caused_by(error),
            );
        }
    }

    /// Brings the stored settings to the layout of `record` before its code activates.
    pub(super) fn prepare_settings(&self, record: &PluginRecord, instance: &dyn PluginInstance) {
        let (Some((store, dirs)), Some(target)) =
            (&self.settings, record.manifest.settings_version())
        else {
            return;
        };
        let id = record.id();
        if let Err(problem) = self.migrate(store.as_ref(), dirs, record, instance, target) {
            self.settings_problem(problem.with("plugin", id.as_str()));
        }
    }

    fn migrate(
        &self,
        store: &dyn PluginSettingsStore,
        dirs: &PluginDirs,
        record: &PluginRecord,
        instance: &dyn PluginInstance,
        target: u32,
    ) -> Result<()> {
        let id = record.id();
        let stored = store.load(id)?;
        let current = stored.version;
        let failed =
            |code: &'static str, from: u32| Error::new(code).with("from", from).with("to", target);
        match current {
            None => store.save(
                id,
                &StoredSettings {
                    version: Some(target),
                    values: stored.values,
                },
            ),
            Some(from) if from == target => Ok(()),
            Some(from) if from < target => {
                let values = instance
                    .migrate_settings(from, target, &stored.values)
                    .map_err(|cause| {
                        failed("plugin.settings.migration-failed", from).caused_by(cause)
                    })?
                    .unwrap_or(stored.values);
                tracing::info!(plugin = %id, from, to = target, "migrated plugin settings");
                store.save(
                    id,
                    &StoredSettings {
                        version: Some(target),
                        values,
                    },
                )
            }
            Some(from) => match read_snapshot(dirs, record) {
                Some(snapshot) if snapshot.version == Some(target) => {
                    tracing::info!(plugin = %id, from, to = target, "restored plugin settings from before the update");
                    store.save(id, &snapshot)
                }
                _ => Err(failed("plugin.settings.downgrade-unavailable", from)),
            },
        }
    }
}

#[cfg(test)]
#[path = "settings_migration_test.rs"]
mod tests;
