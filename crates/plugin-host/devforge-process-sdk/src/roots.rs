//! Where a build tool's projects are in an opened project: the project itself when it is one,
//! else the folders below it that are (a `backend/` beside a `frontend/`, say). Importer plugins
//! let the user turn the search below off and bound how deep it goes, with two settings of
//! their own (see [`Nested::from_settings`]).

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

/// The setting turning the search below the project on or off, after the plugin's section.
pub const NESTED_KEY: &str = "nestedProjects";
/// The setting bounding how many folders deep the search goes; 0 for no bound.
pub const DEPTH_KEY: &str = "nestedProjectsDepth";
/// Folders looked at, at most, in one search.
pub const MAX_FOLDERS: usize = 50_000;
/// Folders never looked in (besides hidden ones): dependencies and build output.
pub const SKIPPED: &[&str] = &[
    "node_modules",
    "target",
    "build",
    "dist",
    "out",
    "bin",
    "obj",
];

/// How projects below an opened project are looked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Nested {
    /// Whether they are looked for at all.
    pub enabled: bool,
    /// How many folders below the project, at most; `None` for no bound.
    pub depth: Option<usize>,
}

impl Default for Nested {
    /// On, with no bound.
    fn default() -> Self {
        Self {
            enabled: true,
            depth: None,
        }
    }
}

impl Nested {
    /// Read from the settings `<section>.nestedProjects` (a boolean) and
    /// `<section>.nestedProjectsDepth` (a count, 0 for no bound) in `values`; missing or
    /// malformed ones keep their default.
    pub fn from_settings(section: &str, values: &Map<String, Value>) -> Self {
        let default = Self::default();
        let enabled = values
            .get(&format!("{section}.{NESTED_KEY}"))
            .and_then(Value::as_bool)
            .unwrap_or(default.enabled);
        let depth = match values
            .get(&format!("{section}.{DEPTH_KEY}"))
            .and_then(Value::as_u64)
        {
            Some(0) | None => None,
            Some(depth) => usize::try_from(depth).ok(),
        };
        Self { enabled, depth }
    }

    /// The setting keys to ask for, for `section`.
    pub fn keys(section: &str) -> [String; 2] {
        [
            format!("{section}.{NESTED_KEY}"),
            format!("{section}.{DEPTH_KEY}"),
        ]
    }
}

/// The folders of the projects of `project` that `is_root` recognizes: the project itself when
/// it is one; else, as `nested` allows, the folders below it that are, without those inside
/// another (a module's folder belongs to the project holding it). Hidden folders and the
/// [`SKIPPED`] ones are not looked in. Sorted.
pub fn project_roots(
    project: &Path,
    nested: Nested,
    is_root: impl Fn(&Path) -> bool,
) -> Vec<PathBuf> {
    if is_root(project) {
        return vec![project.to_path_buf()];
    }
    if !nested.enabled {
        return Vec::new();
    }
    let mut roots = Vec::new();
    let mut looked = 0usize;
    let mut pending = VecDeque::from([(project.to_path_buf(), 0usize)]);
    while let Some((dir, depth)) = pending.pop_front() {
        if nested.depth.is_some_and(|most| depth >= most) {
            continue;
        }
        let Ok(listing) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut children: Vec<PathBuf> = listing
            .flatten()
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
            .filter(|entry| {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                !name.starts_with('.') && !SKIPPED.contains(&name.as_ref())
            })
            .map(|entry| entry.path())
            .collect();
        children.sort();
        for child in children {
            looked += 1;
            if looked > MAX_FOLDERS {
                roots.sort();
                return roots;
            }
            if is_root(&child) {
                roots.push(child);
            } else {
                pending.push_back((child, depth + 1));
            }
        }
    }
    roots.sort();
    roots
}

#[cfg(test)]
#[path = "roots_test.rs"]
mod tests;
