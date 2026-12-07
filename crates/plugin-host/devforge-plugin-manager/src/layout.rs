//! The user plugin directory, `data_dir/devforge/plugins`:
//!
//! ```text
//! plugins/
//! ├── <plugin id>/                 the installed plugin (one version)
//! ├── staging/<id>@<version>/      verified packages waiting to be installed
//! ├── .rollback/<id>@<version>/    the version an update replaced
//! ├── .trash/                      uninstalled plugins being deleted
//! ├── .settings/<id>@<version>.json  settings as they were before updating from that version
//! ├── disabled-plugins.txt         plugins switched off or quarantined
//! ├── pending-actions.jsonl        changes to complete at the next start
//! └── registry-snapshot.json       the installed manifests, read at start when current
//! ```
//!
//! Plugin ids always contain a dot, so they never collide with the other names.

use std::fs;
use std::path::{Component, Path, PathBuf};

use devforge_base::{Error, PluginId, Result};
use semver::Version;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginDirs {
    root: PathBuf,
}

impl PluginDirs {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    /// The plugin directory under the application data directory.
    pub fn under(data_dir: &Path) -> Self {
        Self::new(data_dir.join("devforge").join("plugins"))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The list of plugins that stay off (see [`DisabledList`](crate::DisabledList)).
    pub fn disabled_list(&self) -> PathBuf {
        self.root.join("disabled-plugins.txt")
    }

    pub fn journal(&self) -> PathBuf {
        self.root.join("pending-actions.jsonl")
    }

    pub fn snapshot(&self) -> PathBuf {
        self.root.join("registry-snapshot.json")
    }

    pub fn staging(&self) -> PathBuf {
        self.root.join("staging")
    }

    /// Where `plugin` at `version` is staged.
    pub fn staged_of(&self, plugin: &PluginId, version: &Version) -> PathBuf {
        self.staging().join(format!("{plugin}@{version}"))
    }

    pub fn rollback(&self) -> PathBuf {
        self.root.join(".rollback")
    }

    pub fn trash(&self) -> PathBuf {
        self.root.join(".trash")
    }

    pub fn live(&self, plugin: &PluginId) -> PathBuf {
        self.root.join(plugin.as_str())
    }

    /// The settings `plugin` had while at `version`, saved before updating away from it.
    pub fn settings_snapshot(&self, plugin: &PluginId, version: &Version) -> PathBuf {
        self.root
            .join(".settings")
            .join(format!("{plugin}@{version}.json"))
    }

    pub fn rollback_of(&self, plugin: &PluginId, version: &Version) -> PathBuf {
        self.rollback().join(format!("{plugin}@{version}"))
    }

    /// Kept previous versions of `plugin`.
    pub fn rollbacks(&self, plugin: &PluginId) -> Vec<PathBuf> {
        let prefix = format!("{plugin}@");
        let Ok(listing) = fs::read_dir(self.rollback()) else {
            return Vec::new();
        };
        let mut found: Vec<PathBuf> = listing
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().starts_with(&prefix))
            .map(|entry| entry.path())
            .collect();
        found.sort();
        found
    }

    /// A staged directory named in the journal: relative to the root, or absolute, but always
    /// directly inside `staging/`.
    pub fn resolve_staged(&self, staged: &Path) -> Result<PathBuf> {
        let path = if staged.is_absolute() {
            staged.to_path_buf()
        } else {
            self.root.join(staged)
        };
        let inside = path.strip_prefix(self.staging()).is_ok_and(|rest| {
            let mut parts = rest.components();
            matches!(parts.next(), Some(Component::Normal(_))) && parts.next().is_none()
        });
        if inside {
            Ok(path)
        } else {
            Err(Error::new("plugin.staging.outside").with("path", staged.display().to_string()))
        }
    }
}

#[cfg(test)]
#[path = "layout_test.rs"]
mod tests;
