//! Paths as the IDE hands them around.

use std::io;
use std::path::{Component, Path, PathBuf, Prefix};

/// `path` made absolute with links resolved, as [`std::fs::canonicalize`] does, but written the
/// way people and other programs write it: on Windows `C:\…` and `\\server\share\…` rather than
/// the verbatim `\\?\C:\…` and `\\?\UNC\server\share\…`, so the same file compares and shows the
/// same wherever its path came from.
pub fn canonical(path: &Path) -> io::Result<PathBuf> {
    Ok(plain(&std::fs::canonicalize(path)?))
}

/// `path` without a verbatim disk or share prefix; any other path as it is.
pub fn plain(path: &Path) -> PathBuf {
    let mut components = path.components();
    let Some(Component::Prefix(prefix)) = components.next() else {
        return path.to_path_buf();
    };
    let start = match prefix.kind() {
        Prefix::VerbatimDisk(letter) => format!("{}:\\", char::from(letter)),
        Prefix::VerbatimUNC(server, share) => format!(
            "\\\\{}\\{}\\",
            server.to_string_lossy(),
            share.to_string_lossy()
        ),
        _ => return path.to_path_buf(),
    };
    let mut plain = PathBuf::from(start);
    for component in components {
        if component != Component::RootDir {
            plain.push(component);
        }
    }
    plain
}

/// Whether a file called `name` is one a plugin declares as `declared`: a whole name such as
/// `Dockerfile`, or with `.*` at its end one with any further ending, such as `Dockerfile.*` for
/// `Dockerfile.dev`. Case does not matter.
pub fn file_name_is(declared: &str, name: &str) -> bool {
    let (declared, name) = (declared.to_lowercase(), name.to_lowercase());
    match declared.strip_suffix('*') {
        Some(start) if start.ends_with('.') => name.len() > start.len() && name.starts_with(start),
        _ => name == declared,
    }
}

/// How many folders up a [`Within`] looks for its file.
const MAX_UP: usize = 16;

/// A place in projects of one kind: the folder `folder` beside a file called `beside`, such as
/// `templates` beside `Chart.yaml`, and what is below it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Within {
    pub beside: String,
    pub folder: String,
}

impl Within {
    /// Whether the file at `path` is there.
    pub fn holds(&self, path: &Path) -> bool {
        let named = |folder: &&Path| {
            folder
                .file_name()
                .is_some_and(|n| n == self.folder.as_str())
        };
        let mut folders = path.ancestors().skip(1).take(MAX_UP).filter(named);
        folders.any(|folder| {
            let beside = folder.parent().map(|parent| parent.join(&self.beside));
            beside.is_some_and(|file| file.is_file())
        })
    }
}

#[cfg(test)]
#[path = "path_test.rs"]
mod tests;
