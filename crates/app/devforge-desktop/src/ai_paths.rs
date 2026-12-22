//! Where the files the AI reaches really are. A path's text is not enough to tell: a link of the
//! project can lead out of it or to a file the ignore rules keep home, and where names have no
//! case `.ENV` is `.env`.

use std::path::{Path, PathBuf};

use devforge_ai::Ignore;

/// Where a path of a project leads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// Into the project: relative to its root, `/`-separated, named as on the disk.
    Inside(String),
    /// Somewhere else, or nowhere that can be told (a link to nothing).
    Outside(PathBuf),
}

/// Where `path`, a path of the project at `root`, leads. What does not exist yet is placed by the
/// folder it would be in.
pub fn place(root: &Path, path: &Path) -> Place {
    let outside = || Place::Outside(path.to_path_buf());
    // A root that is not on the disk has no links to follow.
    let (base, mut at) = match root.canonicalize() {
        Ok(real) => (real, path.to_path_buf()),
        Err(_) => (root.to_path_buf(), PathBuf::new()),
    };
    let mut missing = Vec::new();
    let real = if at.as_os_str().is_empty() {
        path.to_path_buf()
    } else {
        loop {
            if let Ok(real) = at.canonicalize() {
                break real;
            }
            // It is there, but leads nowhere: creating it would create what it points to.
            if at.symlink_metadata().is_ok() {
                return outside();
            }
            let Some(name) = at.file_name().map(std::ffi::OsStr::to_os_string) else {
                return outside();
            };
            missing.push(name);
            at.pop();
        }
    };
    let Ok(relative) = real.strip_prefix(&base) else {
        return Place::Outside(real);
    };
    let parts: Vec<String> = relative
        .components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .chain(
            missing
                .iter()
                .rev()
                .map(|name| name.to_string_lossy().into_owned()),
        )
        .collect();
    Place::Inside(parts.join("/"))
}

/// Whether `ignore` keeps the file at `relative` in the project at `root` on the machine, by the
/// name given or by the file it leads to. A file outside the project is told by its name.
pub fn kept_home(ignore: &Ignore, root: &Path, relative: &str) -> bool {
    if ignore.ignores(relative) {
        return true;
    }
    match place(root, &root.join(relative)) {
        Place::Inside(real) => real != relative && ignore.ignores(&real),
        Place::Outside(real) => real
            .file_name()
            .is_some_and(|name| ignore.ignores(&name.to_string_lossy())),
    }
}

#[cfg(test)]
#[path = "ai_paths_test.rs"]
mod tests;
