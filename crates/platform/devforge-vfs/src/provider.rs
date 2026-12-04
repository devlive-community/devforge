//! The contract every file system provider implements.

use devforge_base::{Error, Result};
use serde::{Deserialize, Serialize};

use crate::path::VfsPath;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FileKind {
    File,
    Directory,
    /// Devices, sockets and similar entries the IDE does not open.
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Metadata {
    pub kind: FileKind,
    /// Size in bytes (0 for directories).
    pub len: u64,
    /// Last modification as milliseconds since the Unix epoch, when the provider knows it.
    pub modified_ms: Option<i64>,
    pub readonly: bool,
    /// The entry is a symbolic link; `kind` and `len` describe its target.
    pub symlink: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DirEntry {
    pub path: VfsPath,
    pub kind: FileKind,
}

/// A source of files for one scheme. Mutating operations default to `vfs.read-only`.
pub trait FileSystemProvider: Send + Sync + std::fmt::Debug {
    /// The scheme this provider serves, e.g. `file`.
    fn scheme(&self) -> &str;

    fn metadata(&self, path: &VfsPath) -> Result<Metadata>;

    fn read(&self, path: &VfsPath) -> Result<Vec<u8>>;

    /// Children of a directory, sorted by path.
    fn read_dir(&self, path: &VfsPath) -> Result<Vec<DirEntry>>;

    /// Replaces the content of a file atomically: readers see either the old or the new
    /// content, never a partial write.
    fn write(&self, path: &VfsPath, bytes: &[u8]) -> Result<()> {
        let _ = bytes;
        Err(read_only(path))
    }

    fn create_dir_all(&self, path: &VfsPath) -> Result<()> {
        Err(read_only(path))
    }

    /// Deletes a file, or a directory with all of its content.
    fn delete(&self, path: &VfsPath) -> Result<()> {
        Err(read_only(path))
    }

    fn rename(&self, from: &VfsPath, to: &VfsPath) -> Result<()> {
        let _ = to;
        Err(read_only(from))
    }
}

pub(crate) fn read_only(path: &VfsPath) -> Error {
    Error::new("vfs.read-only").with("path", path.to_string())
}
