//! The `file://` provider backed by the local disk.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use devforge_base::{Error, Result};

use crate::path::{Scheme, VfsPath};
use crate::provider::{DirEntry, FileKind, FileSystemProvider, Metadata};

#[derive(Debug, Default, Clone, Copy)]
pub struct LocalFileSystem;

impl LocalFileSystem {
    pub fn new() -> Self {
        Self
    }

    fn local(path: &VfsPath) -> Result<PathBuf> {
        path.to_local()
            .ok_or_else(|| Error::new("vfs.scheme.mismatch").with("path", path.to_string()))
    }
}

/// Maps an I/O error to a stable code; the OS message is kept as a parameter for diagnostics.
pub(crate) fn io_error(error: &io::Error, path: &Path) -> Error {
    let code = match error.kind() {
        io::ErrorKind::NotFound => "vfs.io.not-found",
        io::ErrorKind::PermissionDenied => "vfs.io.permission-denied",
        io::ErrorKind::AlreadyExists => "vfs.io.already-exists",
        io::ErrorKind::DirectoryNotEmpty => "vfs.io.directory-not-empty",
        io::ErrorKind::IsADirectory => "vfs.io.is-a-directory",
        io::ErrorKind::NotADirectory => "vfs.io.not-a-directory",
        _ => "vfs.io.failed",
    };
    Error::new(code)
        .with("path", path.display().to_string())
        .with("reason", error.to_string())
}

fn kind_of(file_type: fs::FileType) -> FileKind {
    if file_type.is_dir() {
        FileKind::Directory
    } else if file_type.is_file() {
        FileKind::File
    } else {
        FileKind::Other
    }
}

impl FileSystemProvider for LocalFileSystem {
    fn scheme(&self) -> &str {
        Scheme::FILE
    }

    fn metadata(&self, path: &VfsPath) -> Result<Metadata> {
        let local = Self::local(path)?;
        let link = fs::symlink_metadata(&local).map_err(|err| io_error(&err, &local))?;
        let symlink = link.file_type().is_symlink();
        let target = if symlink {
            fs::metadata(&local).map_err(|err| io_error(&err, &local))?
        } else {
            link
        };
        let kind = kind_of(target.file_type());
        let modified_ms = target
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .and_then(|duration| i64::try_from(duration.as_millis()).ok());
        Ok(Metadata {
            kind,
            len: if kind == FileKind::Directory {
                0
            } else {
                target.len()
            },
            modified_ms,
            readonly: target.permissions().readonly(),
            symlink,
        })
    }

    fn read(&self, path: &VfsPath) -> Result<Vec<u8>> {
        let local = Self::local(path)?;
        fs::read(&local).map_err(|err| io_error(&err, &local))
    }

    fn read_dir(&self, path: &VfsPath) -> Result<Vec<DirEntry>> {
        let local = Self::local(path)?;
        let entries = fs::read_dir(&local).map_err(|err| io_error(&err, &local))?;
        let mut children = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|err| io_error(&err, &local))?;
            let name = entry.file_name();
            // Names that are not valid UTF-8 cannot be addressed by a VfsPath and are skipped.
            let Some(name) = name.to_str().filter(|name| !half_saved(name)) else {
                continue;
            };
            let file_type = entry
                .file_type()
                .map_err(|err| io_error(&err, &entry.path()))?;
            let kind = if file_type.is_symlink() {
                fs::metadata(entry.path()).map_or(FileKind::Other, |meta| kind_of(meta.file_type()))
            } else {
                kind_of(file_type)
            };
            children.push(DirEntry {
                path: path.join(name)?,
                kind,
            });
        }
        children.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(children)
    }

    fn write(&self, path: &VfsPath, bytes: &[u8]) -> Result<()> {
        atomic_write(&Self::local(path)?, bytes)
    }

    fn create_dir_all(&self, path: &VfsPath) -> Result<()> {
        let local = Self::local(path)?;
        fs::create_dir_all(&local).map_err(|err| io_error(&err, &local))
    }

    fn delete(&self, path: &VfsPath) -> Result<()> {
        let local = Self::local(path)?;
        let meta = fs::symlink_metadata(&local).map_err(|err| io_error(&err, &local))?;
        let result = if meta.is_dir() {
            fs::remove_dir_all(&local)
        } else {
            fs::remove_file(&local)
        };
        result.map_err(|err| io_error(&err, &local))
    }

    fn rename(&self, from: &VfsPath, to: &VfsPath) -> Result<()> {
        let source = Self::local(from)?;
        let target = Self::local(to)?;
        fs::rename(&source, &target).map_err(|err| io_error(&err, &source))
    }
}

/// What the names of files begin with that hold a text until it replaces the one of its file.
const SAVE_PREFIX: &str = ".devforge-save-";

/// Whether `name` is that of a file that is there only while another is saved. Whoever lists a
/// folder leaves it out, or a row would come and go with each save.
pub fn half_saved(name: &str) -> bool {
    name.starts_with(SAVE_PREFIX)
}

/// Writes through a temporary file in the target directory, then renames it over the target.
/// Symlinks are kept: the file they point to is replaced. Existing permissions are preserved.
fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;

    let target = match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => {
            fs::canonicalize(path).map_err(|err| io_error(&err, path))?
        }
        _ => path.to_path_buf(),
    };
    let directory = target
        .parent()
        .ok_or_else(|| Error::new("vfs.path.invalid").with("path", path.display().to_string()))?;
    let existing_permissions = fs::metadata(&target).ok().map(|meta| meta.permissions());

    let mut temp = tempfile::Builder::new()
        .prefix(SAVE_PREFIX)
        .tempfile_in(directory)
        .map_err(|err| io_error(&err, directory))?;
    temp.write_all(bytes)
        .and_then(|()| temp.as_file().sync_all())
        .map_err(|err| io_error(&err, &target))?;
    if let Some(permissions) = existing_permissions {
        fs::set_permissions(temp.path(), permissions).map_err(|err| io_error(&err, &target))?;
    }
    temp.persist(&target)
        .map_err(|err| io_error(&err.error, &target))?;
    Ok(())
}

#[cfg(test)]
#[path = "local_test.rs"]
mod tests;
