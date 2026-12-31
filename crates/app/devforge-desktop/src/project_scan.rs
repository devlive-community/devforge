//! Looks through a project that opens for the files plugins wait for
//! (`workspaceContains:<glob>` activation events), so those plugins start with it.
//!
//! The walk is bounded: hidden folders and the usual dependency and build output folders are
//! skipped, and it stops after [`MAX_ENTRIES`] entries or once every plugin has a match.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use devforge_plugin_manager::glob_matches;

/// Entries looked at, at most, in one project.
pub const MAX_ENTRIES: usize = 20_000;
/// Folders deeper than this are not entered.
pub const MAX_DEPTH: usize = 8;
/// Folders never entered (besides hidden ones): dependencies and build output.
pub const SKIPPED: &[&str] = &[
    "node_modules",
    "target",
    "build",
    "dist",
    "out",
    "bin",
    "obj",
];

/// Whether a file (its path relative to the project, with `/`) is outside hidden folders and
/// those of dependencies and build output.
pub fn is_own(relative: &str) -> bool {
    let folders = relative.rsplit_once('/').map_or("", |(folders, _)| folders);
    !folders
        .split('/')
        .any(|name| name.starts_with('.') || SKIPPED.contains(&name))
}

/// The keys (plugins, or anything else) of `patterns` with a file of `root` matching one of
/// their globs.
pub fn matching<K: Ord + Clone>(root: &Path, patterns: &BTreeMap<K, Vec<String>>) -> BTreeSet<K> {
    let mut found = BTreeSet::new();
    if patterns.is_empty() {
        return found;
    }
    let mut seen = 0usize;
    // Breadth first, so files near the root are found before the budget runs out.
    let mut folders = std::collections::VecDeque::from([(root.to_path_buf(), String::new(), 0)]);
    while let Some((dir, prefix, depth)) = folders.pop_front() {
        let Ok(listing) = fs::read_dir(&dir) else {
            continue;
        };
        let mut entries: Vec<_> = listing.flatten().collect();
        entries.sort_by_key(fs::DirEntry::file_name);
        for entry in entries {
            seen += 1;
            if seen > MAX_ENTRIES {
                return found;
            }
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if devforge_vfs::half_saved(&name) {
                continue;
            }
            let relative = format!("{prefix}{name}");
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                if depth + 1 < MAX_DEPTH
                    && !name.starts_with('.')
                    && !SKIPPED.contains(&name.as_str())
                {
                    folders.push_back((entry.path(), format!("{relative}/"), depth + 1));
                }
                continue;
            }
            for (plugin, globs) in patterns {
                if !found.contains(plugin) && globs.iter().any(|glob| glob_matches(glob, &relative))
                {
                    found.insert(plugin.clone());
                }
            }
            if found.len() == patterns.len() {
                return found;
            }
        }
    }
    found
}

#[cfg(test)]
#[path = "project_scan_test.rs"]
mod tests;
