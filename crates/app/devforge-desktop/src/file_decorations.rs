//! File decorations: how plugins mark files of a project for the user, such as their state
//! in version control. The pages color the files so marked wherever they name them (the
//! project view, editor tabs, recent files, search results).
//!
//! A plugin sends the whole set it has for a project at once, replacing what it sent before:
//! the notification `decorations/files` (`{project, entries}`), each entry `{path, kind,
//! folder?, tooltip?}`: `path` absolute and inside the project, `kind` one of [`Kind`],
//! `folder` when the entry stands for everything under a folder (an untracked or ignored
//! folder), `tooltip` a message of the plugin. An empty `entries` takes its marks away.
//!
//! Pages hear `files/decorations` (`{plugin, project, entries}`) for every change, and ask
//! `files/decorations` (→ `[{plugin, entries}]`) for their project's when they start.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};

use devforge_base::{Error, PluginId, Result};
use devforge_protocol::Router;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::projects::Shell;
use crate::sessions::Windows;

/// What the pages hear when a plugin's marks change.
pub const CHANGED: &str = "files/decorations";
/// The notification a plugin sends.
pub const SET: &str = "decorations/files";
/// Entries one plugin may send for one project, at most.
pub const MAX_ENTRIES: usize = 100_000;

/// What a mark says; the pages give each its own color.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Added,
    Modified,
    Deleted,
    Renamed,
    Untracked,
    Ignored,
    Conflict,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Entry {
    pub path: PathBuf,
    pub kind: Kind,
    /// Stands for everything under the folder at `path`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub folder: bool,
    /// A message of the plugin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tooltip: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetParams {
    project: PathBuf,
    #[serde(default)]
    entries: Vec<Entry>,
}

/// Whether `path` is absolute, holds no `..` and lies inside `root`.
fn inside(root: &Path, path: &Path) -> bool {
    path.is_absolute()
        && !path.components().any(|c| matches!(c, Component::ParentDir))
        && path.starts_with(root)
}

type Key = (PluginId, PathBuf);

#[derive(Debug)]
pub struct FileDecorations {
    windows: Arc<Windows>,
    marks: Mutex<BTreeMap<Key, Arc<Vec<Entry>>>>,
}

impl FileDecorations {
    pub fn new(windows: Arc<Windows>) -> Self {
        Self {
            windows,
            marks: Mutex::default(),
        }
    }

    fn marks(&self) -> std::sync::MutexGuard<'_, BTreeMap<Key, Arc<Vec<Entry>>>> {
        self.marks.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// What `plugin` sent with [`SET`]: its marks for a project, replacing the earlier ones.
    pub fn set(&self, plugin: &PluginId, params: Value) -> Result<()> {
        let params: SetParams = serde_json::from_value(params).map_err(|e| {
            Error::new("decorations.invalid")
                .with("plugin", plugin.as_str())
                .with("reason", e.to_string())
        })?;
        if !params.project.is_absolute() {
            return Err(Error::new("decorations.invalid")
                .with("plugin", plugin.as_str())
                .with("reason", "the project is not an absolute path"));
        }
        if params.entries.len() > MAX_ENTRIES {
            return Err(Error::new("decorations.too-many")
                .with("plugin", plugin.as_str())
                .with("count", params.entries.len()));
        }
        let entries: Vec<Entry> = params
            .entries
            .into_iter()
            .filter(|entry| inside(&params.project, &entry.path))
            .collect();
        let key = (plugin.clone(), params.project.clone());
        {
            let mut marks = self.marks();
            if entries.is_empty() {
                if marks.remove(&key).is_none() {
                    return Ok(());
                }
            } else if marks.get(&key).is_some_and(|kept| **kept == entries) {
                return Ok(());
            } else {
                marks.insert(key, Arc::new(entries.clone()));
            }
        }
        self.windows.notify_all(
            CHANGED,
            json!({ "plugin": plugin, "project": params.project, "entries": entries }),
        );
        Ok(())
    }

    /// Every plugin's marks for the project at `root`.
    pub fn of(&self, root: &Path) -> Vec<Value> {
        self.marks()
            .iter()
            .filter(|((_, project), _)| project == root)
            .map(|((plugin, _), entries)| json!({ "plugin": plugin, "entries": **entries }))
            .collect()
    }

    /// Takes away the marks of `plugin`, which stopped contributing.
    pub fn remove_plugin(&self, plugin: &PluginId) {
        let gone: Vec<PathBuf> = {
            let mut marks = self.marks();
            let keys: Vec<Key> = marks.keys().filter(|(p, _)| p == plugin).cloned().collect();
            keys.into_iter()
                .filter_map(|key| marks.remove(&key).map(|_| key.1))
                .collect()
        };
        for project in gone {
            self.windows.notify_all(
                CHANGED,
                json!({ "plugin": plugin, "project": project, "entries": [] }),
            );
        }
    }

    /// Adds `files/decorations` for `window` to `router`.
    pub fn serve(
        self: &Arc<Self>,
        window: &str,
        shell: Arc<dyn Shell>,
        router: &mut Router,
    ) -> Result<()> {
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request(CHANGED, move |_params, _context| {
            Ok(match shell.project_of(&label) {
                Some(root) => Value::Array(this.of(&root)),
                None => json!([]),
            })
        })?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "file_decorations_test.rs"]
mod tests;
