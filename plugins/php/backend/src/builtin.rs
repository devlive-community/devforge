//! The functions and classes PHP itself brings, as the interpreter in use tells: with all its
//! extensions, and only those.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use devforge_classes::File;
use devforge_native::sdk;

use crate::read;

/// Writes them as declarations.
const SCRIPT: &str = include_str!("builtin.php");

#[derive(Debug, Default)]
pub struct Builtins {
    read: Mutex<HashMap<PathBuf, Option<Arc<File>>>>,
}

impl Builtins {
    /// What the PHP at `php` brings; none while another request asks it.
    pub fn of(&self, php: &Path) -> Option<Arc<File>> {
        let lock = || self.read.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(known) = lock().get(php) {
            return known.clone();
        }
        lock().insert(php.to_path_buf(), None);
        let script = SCRIPT.strip_prefix("<?php").unwrap_or(SCRIPT);
        let said = sdk::ask(php, &["-d", "display_errors=0", "-r", script])?;
        // Warnings of extensions that could not be loaded may come first.
        let text = &said[said.find("<?php")?..];
        let mut file = read::read(Path::new(""), text);
        file.builtin = true;
        let file = Arc::new(file);
        lock().insert(php.to_path_buf(), Some(Arc::clone(&file)));
        Some(file)
    }
}
