//! The Git repositories of an opened project: the one it is in (the project itself, or a
//! folder above it), else those in the folders below it.

use std::path::{Path, PathBuf};

use devforge_process_sdk::roots::{Nested, project_roots};

/// Whether `dir` is the top of a repository: it holds `.git` (a folder, or a file pointing
/// to one for worktrees and submodules).
pub fn is_repository(dir: &Path) -> bool {
    dir.join(".git").exists()
}

/// The repositories of `project`.
pub fn repositories(project: &Path) -> Vec<PathBuf> {
    let mut at = Some(project);
    while let Some(dir) = at {
        if is_repository(dir) {
            return vec![dir.to_path_buf()];
        }
        at = dir.parent();
    }
    project_roots(project, Nested::default(), is_repository)
}

/// The file `path` (with `/`, relative to `root`) on disk; `None` when it would lead out of
/// the repository.
pub fn file_in(root: &Path, path: &str) -> Option<PathBuf> {
    let relative = Path::new(path);
    let inside = !path.is_empty()
        && relative
            .components()
            .all(|part| matches!(part, std::path::Component::Normal(_)));
    inside.then(|| root.join(relative))
}

#[cfg(test)]
#[path = "repos_test.rs"]
mod tests;
