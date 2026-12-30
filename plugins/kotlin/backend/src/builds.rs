//! The builds in a project's folder. The language server reads the build of a folder it is given,
//! not those below it, so in a repository of several builds each is named to it.

use std::path::{Path, PathBuf};

/// A folder with one of these is a build of its own.
const BUILD_FILES: [&str; 6] = [
    "settings.gradle.kts",
    "settings.gradle",
    "build.gradle.kts",
    "build.gradle",
    "pom.xml",
    "workspace.json",
];
/// Folders that hold what builds make or get.
const LEFT_OUT: [&str; 4] = ["build", "node_modules", "out", "target"];
/// How deep below the project a build is looked for.
const DEPTH: usize = 4;
/// The most builds the server is given.
const MOST: usize = 16;

fn is_build(folder: &Path) -> bool {
    BUILD_FILES.iter().any(|name| folder.join(name).is_file())
}

/// The folders of the builds below `project`, those nearest to it first; none when it is a build
/// itself or has none.
pub fn below(project: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    if is_build(project) {
        return found;
    }
    let mut level = vec![project.to_path_buf()];
    for _ in 0..DEPTH {
        let mut next = Vec::new();
        for folder in level {
            let entries = std::fs::read_dir(&folder).into_iter().flatten().flatten();
            let mut inside: Vec<PathBuf> = entries
                .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
                .filter(|entry| {
                    let name = entry.file_name();
                    let name = name.to_string_lossy();
                    !name.starts_with('.') && !LEFT_OUT.contains(&name.as_ref())
                })
                .map(|entry| entry.path())
                .collect();
            inside.sort();
            for folder in inside {
                if !is_build(&folder) {
                    next.push(folder);
                } else if found.len() < MOST {
                    found.push(folder);
                }
            }
        }
        level = next;
    }
    found
}

#[cfg(test)]
#[path = "builds_test.rs"]
mod tests;
