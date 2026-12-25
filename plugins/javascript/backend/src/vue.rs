//! The language server for Vue components: a script of this plugin that Node.js runs with the
//! `vue-tsc` and the TypeScript the project installed, so that components are understood as the
//! project's own type check does. It runs code of the project, so only where the user allowed it
//! (see [`crate::consent`]).

use std::path::{Path, PathBuf};

use devforge_base::Result;
use serde_json::{Value, json};

use crate::run::{Find, found};
use crate::testing::keep;

const SERVER: &str = include_str!("vue-server.js");
/// The first major version of `vue-tsc` the script works with.
const OLDEST: u32 = 2;
/// How deep below the project a package with Vue is looked for, and in how many folders.
const DEPTH: usize = 4;
const FOLDERS: usize = 2_000;

/// The `vue-tsc` installed in the project at `root`, or in a package of it.
pub fn checker(root: &Path) -> Option<PathBuf> {
    let mut left = std::collections::VecDeque::from([(root.to_path_buf(), 0)]);
    let mut seen = 0;
    while let Some((folder, depth)) = left.pop_front() {
        let package = folder.join("node_modules/vue-tsc");
        if major(&package).is_some_and(|major| major >= OLDEST) {
            return Some(package);
        }
        seen += 1;
        if depth == DEPTH || seen > FOLDERS {
            continue;
        }
        let mut inner: Vec<PathBuf> = std::fs::read_dir(&folder)
            .into_iter()
            .flatten()
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
            .filter(|entry| {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                !name.starts_with('.') && !matches!(&*name, "node_modules" | "target" | "dist")
            })
            .map(|entry| entry.path())
            .collect();
        inner.sort();
        left.extend(inner.into_iter().map(|folder| (folder, depth + 1)));
    }
    None
}

fn major(package: &Path) -> Option<u32> {
    let text = std::fs::read_to_string(package.join("package.json")).ok()?;
    let package: Value = serde_json::from_str(&text).ok()?;
    package["version"].as_str()?.split('.').next()?.parse().ok()
}

/// How the IDE starts the server with `checker`; `data` is the plugin's folder.
pub fn answer(data: &Path, checker: &Path, find: &Find<'_>) -> Result<Value> {
    let program = keep(data, "vue-server.js", SERVER)?;
    Ok(json!({ "command": found(find, "node")?, "args": [program, checker] }))
}

#[cfg(test)]
#[path = "vue_test.rs"]
mod tests;
