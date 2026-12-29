//! Files in memory for the tests, failing where told to.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};

use crate::Files;

#[derive(Debug, Default, Clone)]
pub struct MemoryFiles {
    pub files: BTreeMap<PathBuf, String>,
    /// Writing, moving or deleting this file fails.
    pub failing: Option<PathBuf>,
}

impl MemoryFiles {
    pub fn with(files: &[(&str, &str)]) -> Self {
        Self {
            files: files
                .iter()
                .map(|(p, t)| (PathBuf::from(p), (*t).to_string()))
                .collect(),
            failing: None,
        }
    }

    fn refuse(&self, path: &Path) -> Result<()> {
        if self.failing.as_deref() == Some(path) {
            return Err(Error::new("test.failed").with("path", path.display().to_string()));
        }
        Ok(())
    }
}

impl Files for MemoryFiles {
    fn read(&self, path: &Path) -> Option<String> {
        self.files.get(path).cloned()
    }

    fn exists(&self, path: &Path) -> bool {
        self.files.keys().any(|file| file.starts_with(path))
    }

    fn write(&mut self, path: &Path, text: &str) -> Result<()> {
        self.refuse(path)?;
        self.files.insert(path.to_path_buf(), text.to_string());
        Ok(())
    }

    fn rename(&mut self, from: &Path, to: &Path) -> Result<()> {
        self.refuse(from)?;
        if let Some(text) = self.files.remove(from) {
            self.files.insert(to.to_path_buf(), text);
            return Ok(());
        }
        let inside: Vec<PathBuf> = self
            .files
            .keys()
            .filter(|path| path.starts_with(from))
            .cloned()
            .collect();
        if inside.is_empty() {
            return Err(Error::new("test.missing"));
        }
        for path in inside {
            let there = to.join(path.strip_prefix(from).unwrap_or(&path));
            if let Some(text) = self.files.remove(&path) {
                self.files.insert(there, text);
            }
        }
        Ok(())
    }

    fn delete(&mut self, path: &Path) -> Result<()> {
        self.refuse(path)?;
        self.files
            .remove(path)
            .map(|_| ())
            .ok_or_else(|| Error::new("test.missing"))
    }
}
