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

#[cfg(test)]
#[path = "path_test.rs"]
mod tests;
