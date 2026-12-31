//! What the languages' plugins answer about the libraries a project uses (`libraries` of the
//! extension point `projectLibraries`): folders of sources outside the project.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

/// Folders that hold what builds make or get.
const LEFT_OUT: [&str; 6] = ["build", "dist", "node_modules", "out", "target", "vendor"];
/// How deep below the project a file is looked for.
const DEPTH: usize = 4;
/// The most files answered.
const MOST: usize = 32;

/// The files called `name` in the project at `root` and the folders below it, those nearest to
/// it first.
pub fn named(root: &Path, name: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut level = vec![root.to_path_buf()];
    for _ in 0..=DEPTH {
        let mut next = Vec::new();
        for folder in level {
            let file = folder.join(name);
            if file.is_file() && found.len() < MOST {
                found.push(file);
            }
            let entries = std::fs::read_dir(&folder).into_iter().flatten().flatten();
            let inside = entries
                .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
                .filter(|entry| {
                    let name = entry.file_name();
                    let name = name.to_string_lossy();
                    !name.starts_with('.') && !LEFT_OUT.contains(&name.as_ref())
                })
                .map(|entry| entry.path());
            next.extend(inside);
        }
        next.sort();
        level = next;
    }
    found
}

/// The answer for the language's own library, `sdk`, and `libraries`, each a name and its
/// folder; those not there are left out, and one found twice is told once.
pub fn answer(
    sdk: Option<(String, PathBuf)>,
    libraries: impl IntoIterator<Item = (String, PathBuf)>,
) -> Value {
    let mut told: Vec<(String, PathBuf, bool)> = Vec::new();
    let sdk = sdk.into_iter().map(|(name, folder)| (name, folder, true));
    let others = libraries
        .into_iter()
        .map(|(name, folder)| (name, folder, false));
    for (name, folder, sdk) in sdk.chain(others) {
        if folder.is_dir() && !told.iter().any(|(_, known, _)| *known == folder) {
            told.push((name, folder, sdk));
        }
    }
    let libraries: Vec<Value> = told
        .iter()
        .map(|(name, folder, sdk)| json!({ "name": name, "classes": [folder], "sdk": sdk }))
        .collect();
    json!({ "libraries": libraries })
}

#[cfg(test)]
#[path = "libraries_test.rs"]
mod tests;
