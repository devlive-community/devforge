//! Scheme-qualified, normalized file paths.
//!
//! Text form: `<scheme>://<path>`, for example
//! `file:///home/me/demo/Main.java`, `jar:///libs/a.jar!/org/A.class`,
//! `jrt:///java.base/java/lang/String.class`, `untitled:///Untitled-1`.
//! The path part always starts with `/`, uses `/` separators and contains no `.`/`..`
//! segments. Archive entries use `!/` to separate the archive from the entry; archives may
//! nest (`jar:///a.zip!/lib/b.jar!/C.class`).

use std::fmt;
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::Arc;

use devforge_base::{Error, Result};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// The provider namespace of a path. Plugins may register additional schemes.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Scheme(Arc<str>);

impl Scheme {
    pub const FILE: &'static str = "file";
    pub const JAR: &'static str = "jar";
    pub const JRT: &'static str = "jrt";
    pub const UNTITLED: &'static str = "untitled";

    /// Lowercase ASCII letters, digits and `-`, starting with a letter.
    pub fn parse(text: &str) -> Result<Self> {
        let mut bytes = text.bytes();
        let valid = bytes.next().is_some_and(|b| b.is_ascii_lowercase())
            && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        if valid {
            Ok(Self(Arc::from(text)))
        } else {
            Err(Error::new("vfs.scheme.invalid").with("scheme", text))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Scheme {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// An immutable, normalized path. Cheap to clone.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct VfsPath {
    scheme: Scheme,
    path: Arc<str>,
}

impl VfsPath {
    /// Builds a path from a scheme and a `/`-separated path, normalizing it.
    pub fn new(scheme: Scheme, path: &str) -> Result<Self> {
        Ok(Self {
            path: Arc::from(normalize(path)?.as_str()),
            scheme,
        })
    }

    /// Parses the text form `<scheme>://<path>`.
    pub fn parse(text: &str) -> Result<Self> {
        let (scheme, path) = text
            .split_once("://")
            .ok_or_else(|| Error::new("vfs.path.invalid").with("path", text))?;
        Self::new(Scheme::parse(scheme)?, path)
    }

    /// A `file://` path for an absolute local path.
    pub fn from_local(path: &Path) -> Result<Self> {
        if !path.is_absolute() {
            return Err(
                Error::new("vfs.path.not-absolute").with("path", path.display().to_string())
            );
        }
        let mut text = String::new();
        for component in path.components() {
            match component {
                Component::Prefix(prefix) => match prefix.kind() {
                    // `C:` and the verbatim `\\?\C:` that `canonicalize` returns on Windows
                    // name the same drive.
                    Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => {
                        text.push('/');
                        text.push(char::from(letter).to_ascii_uppercase());
                        text.push(':');
                    }
                    Prefix::UNC(server, share) | Prefix::VerbatimUNC(server, share) => {
                        text.push_str("//");
                        text.push_str(&server.to_string_lossy());
                        text.push('/');
                        text.push_str(&share.to_string_lossy());
                    }
                    _ => {
                        text.push('/');
                        text.push_str(&prefix.as_os_str().to_string_lossy().replace('\\', "/"));
                    }
                },
                Component::RootDir => {}
                Component::CurDir => {}
                Component::ParentDir => text.push_str("/.."),
                Component::Normal(part) => {
                    text.push('/');
                    text.push_str(&part.to_string_lossy());
                }
            }
        }
        Self::new(Scheme(Arc::from(Scheme::FILE)), &text)
    }

    /// The local path of a `file://` path; `None` for any other scheme.
    pub fn to_local(&self) -> Option<PathBuf> {
        if self.scheme.as_str() != Scheme::FILE {
            return None;
        }
        let path = &*self.path;
        // `/C:/x` on Windows becomes `C:/x`.
        let bytes = path.as_bytes();
        let windows_drive = bytes.len() >= 3 && bytes[2] == b':' && bytes[1].is_ascii_alphabetic();
        Some(PathBuf::from(if windows_drive { &path[1..] } else { path }))
    }

    pub fn scheme(&self) -> &Scheme {
        &self.scheme
    }

    /// The normalized path part, always starting with `/`.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// The last segment, or `None` for the root.
    pub fn file_name(&self) -> Option<&str> {
        let name = self.path.rsplit('/').next()?;
        (!name.is_empty()).then_some(name)
    }

    /// The text after the last `.` of the file name (`None` for dotfiles such as `.gitignore`).
    pub fn extension(&self) -> Option<&str> {
        let name = self.file_name()?;
        let (stem, extension) = name.rsplit_once('.')?;
        (!stem.is_empty() && !extension.is_empty()).then_some(extension)
    }

    /// The containing directory; `None` for the root. An archive entry's parent at the top of
    /// the archive is the archive root (`jar:///a.jar!/`).
    pub fn parent(&self) -> Option<Self> {
        if self.path.len() <= 1 || self.path.ends_with("!/") {
            return None;
        }
        let cut = self.path.rfind('/')?;
        let parent = if cut == 0 {
            "/"
        } else if self.path[..cut].ends_with('!') {
            &self.path[..=cut]
        } else {
            &self.path[..cut]
        };
        Some(Self {
            scheme: self.scheme.clone(),
            path: Arc::from(parent),
        })
    }

    /// Appends a relative `/`-separated path (which may use `..`).
    pub fn join(&self, relative: &str) -> Result<Self> {
        let base = if self.path.ends_with('/') {
            self.path.to_string()
        } else {
            format!("{}/", self.path)
        };
        Self::new(self.scheme.clone(), &format!("{base}{relative}"))
    }

    /// True when `self` is `other` or lies below it.
    pub fn starts_with(&self, other: &Self) -> bool {
        if self.scheme != other.scheme {
            return false;
        }
        let prefix = &*other.path;
        self.path.starts_with(prefix)
            && (self.path.len() == prefix.len()
                || prefix.ends_with('/')
                || self.path.as_bytes()[prefix.len()] == b'/')
    }

    /// For an archive entry, the archive path and the entry path inside it (split at the last
    /// `!/`), e.g. `jar:///a.jar!/org/A.class` gives (`/a.jar`, `/org/A.class`).
    pub fn archive_split(&self) -> Option<(&str, &str)> {
        let index = self.path.rfind("!/")?;
        Some((&self.path[..index], &self.path[index + 1..]))
    }
}

/// Collapses separators and `.`/`..` segments, keeping `!/` archive boundaries.
fn normalize(path: &str) -> Result<String> {
    let invalid = || Error::new("vfs.path.invalid").with("path", path);
    if !path.starts_with('/') || path.contains('\0') {
        return Err(invalid());
    }
    let mut out = String::with_capacity(path.len());
    for (index, archive_part) in path.split("!/").enumerate() {
        let mut segments: Vec<&str> = Vec::new();
        for segment in archive_part.split('/') {
            match segment {
                "" | "." => {}
                ".." => {
                    segments.pop().ok_or_else(invalid)?;
                }
                other => segments.push(other),
            }
        }
        if index > 0 {
            out.push('!');
        }
        out.push('/');
        out.push_str(&segments.join("/"));
    }
    Ok(out)
}

impl fmt::Display for VfsPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}://{}", self.scheme.as_str(), self.path)
    }
}

impl fmt::Debug for VfsPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "VfsPath({self})")
    }
}

impl Serialize for VfsPath {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for VfsPath {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
#[path = "path_test.rs"]
mod tests;
