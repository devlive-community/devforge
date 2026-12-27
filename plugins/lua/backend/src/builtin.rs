//! The functions and tables Lua itself brings, as the interpreter in use tells.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use devforge_classes::File;
use devforge_native::sdk;

use crate::read;

/// Writes them as declarations.
const SCRIPT: &str = include_str!("builtin.lua");

#[derive(Debug, Default)]
pub struct Builtins {
    read: Mutex<HashMap<PathBuf, Option<Arc<File>>>>,
}

impl Builtins {
    /// What the Lua at `lua` brings; none while another request asks it.
    pub fn of(&self, lua: &Path) -> Option<Arc<File>> {
        let lock = || self.read.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(known) = lock().get(lua) {
            return known.clone();
        }
        lock().insert(lua.to_path_buf(), None);
        let said = sdk::ask_without(lua, &["-e", SCRIPT], &["LUA_INIT"])?;
        let text = &said[said.find("-- devforge")?..];
        let mut file = read::read(Path::new(""), text);
        file.builtin = true;
        let file = Arc::new(file);
        lock().insert(lua.to_path_buf(), Some(Arc::clone(&file)));
        Some(file)
    }
}

#[cfg(test)]
#[path = "builtin_test.rs"]
mod tests;
