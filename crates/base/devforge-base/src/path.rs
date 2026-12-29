//! Paths as the IDE hands them around.

use std::borrow::Cow;
use std::io;
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::RwLock;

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

/// Files the user has treated as another kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Treated {
    /// The ending of their names (`.a`), or a whole name without one; in lower case.
    pub kind: String,
    /// The ending of the files they are treated as.
    pub ending: String,
}

static TREATED: RwLock<Vec<Treated>> = RwLock::new(Vec::new());

/// Has files treated as `kinds` say from now on, everywhere in this process.
pub fn treat_as(kinds: Vec<Treated>) {
    *TREATED.write().unwrap_or_else(|p| p.into_inner()) = kinds;
}

/// The path by which to tell the kind of the file at `path`: its own, or one with the ending of
/// the files the user has it treated as. It only says what the file is, not where.
pub fn treated(path: &Path) -> Cow<'_, Path> {
    let kinds = TREATED.read().unwrap_or_else(|p| p.into_inner());
    treated_by(&kinds, path)
}

fn treated_by<'a>(kinds: &[Treated], path: &'a Path) -> Cow<'a, Path> {
    let Some(name) = path.file_name().filter(|_| !kinds.is_empty()) else {
        return Cow::Borrowed(path);
    };
    let name = name.to_string_lossy().to_lowercase();
    for Treated { kind, ending } in kinds {
        let start = if kind.starts_with('.') {
            name.strip_suffix(kind.as_str())
                .filter(|start| !start.is_empty())
        } else {
            (name == *kind).then_some(name.as_str())
        };
        if let Some(start) = start {
            return Cow::Owned(path.with_file_name(format!("{start}{ending}")));
        }
    }
    Cow::Borrowed(path)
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
