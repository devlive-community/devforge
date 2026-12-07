//! `disabled-plugins.txt`: plugins the user switched off and plugins in quarantine, kept in
//! a plain file the bootstrapper can read before any database is open.
//!
//! ```text
//! # DevForge plugins that stay off
//! org.devlive.devforge.lombok
//! quarantined org.devlive.devforge.maven
//! ```
//!
//! Blank lines and `#` comments are ignored, and so is a line that does not parse (with a
//! warning): a damaged file must not stop the IDE from starting.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use devforge_base::{Error, PluginId, Result};

const QUARANTINED: &str = "quarantined ";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DisabledList {
    path: PathBuf,
    disabled: BTreeSet<PluginId>,
    quarantined: BTreeSet<PluginId>,
}

fn io_error(path: &Path, error: &std::io::Error) -> Error {
    Error::new("plugin.disabled-list.io")
        .with("path", path.display().to_string())
        .with("reason", error.to_string())
}

impl DisabledList {
    /// Reads the list at `path`; a missing file is an empty list.
    pub fn load(path: PathBuf) -> Result<Self> {
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(io_error(&path, &e)),
        };
        let mut list = Self {
            path,
            ..Self::default()
        };
        for (index, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (set, id) = match line.strip_prefix(QUARANTINED) {
                Some(id) => (&mut list.quarantined, id.trim()),
                None => (&mut list.disabled, line),
            };
            match PluginId::parse(id) {
                Ok(id) => {
                    set.insert(id);
                }
                Err(_) => {
                    tracing::warn!(path = %list.path.display(), line = index + 1, "ignoring a bad disabled-plugins line");
                }
            }
        }
        // A plugin both disabled and quarantined is disabled: the user's choice wins.
        list.quarantined.retain(|id| !list.disabled.contains(id));
        Ok(list)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn is_disabled(&self, id: &PluginId) -> bool {
        self.disabled.contains(id)
    }

    pub fn is_quarantined(&self, id: &PluginId) -> bool {
        self.quarantined.contains(id)
    }

    pub fn disabled(&self) -> &BTreeSet<PluginId> {
        &self.disabled
    }

    pub fn quarantined(&self) -> &BTreeSet<PluginId> {
        &self.quarantined
    }

    /// Marks `id` disabled (or not). Returns whether anything changed.
    pub fn set_disabled(&mut self, id: &PluginId, disabled: bool) -> bool {
        if disabled {
            let removed = self.quarantined.remove(id);
            self.disabled.insert(id.clone()) || removed
        } else {
            self.disabled.remove(id)
        }
    }

    /// Marks `id` quarantined (or restored). A disabled plugin stays disabled.
    pub fn set_quarantined(&mut self, id: &PluginId, quarantined: bool) -> bool {
        if quarantined {
            !self.disabled.contains(id) && self.quarantined.insert(id.clone())
        } else {
            self.quarantined.remove(id)
        }
    }

    /// Writes the list through a temporary file, so a crash leaves the old or the new list.
    pub fn save(&self) -> Result<()> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(|e| io_error(parent, &e))?;
        }
        let mut text = String::from("# DevForge plugins that stay off\n");
        for id in &self.disabled {
            text.push_str(id.as_str());
            text.push('\n');
        }
        for id in &self.quarantined {
            text.push_str(QUARANTINED);
            text.push_str(id.as_str());
            text.push('\n');
        }
        let temp = self.path.with_extension("txt.tmp");
        let mut file = File::create(&temp).map_err(|e| io_error(&temp, &e))?;
        file.write_all(text.as_bytes())
            .and_then(|()| file.sync_all())
            .map_err(|e| io_error(&temp, &e))?;
        drop(file);
        fs::rename(&temp, &self.path).map_err(|e| io_error(&self.path, &e))
    }
}

#[cfg(test)]
#[path = "disabled_test.rs"]
mod tests;
