//! The VFS facade: files are interned to ids and operations are routed by scheme.

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use devforge_base::{Error, FileId, Result};

use crate::encoding::{TextFormat, encode_text};
use crate::file_table::FileTable;
use crate::local::LocalFileSystem;
use crate::path::VfsPath;
use crate::provider::{DirEntry, FileSystemProvider, Metadata};

#[derive(Debug)]
pub struct Vfs {
    files: FileTable,
    providers: RwLock<HashMap<String, Arc<dyn FileSystemProvider>>>,
}

impl Default for Vfs {
    fn default() -> Self {
        Self::new()
    }
}

impl Vfs {
    /// A VFS with the local `file://` provider registered.
    pub fn new() -> Self {
        let vfs = Self {
            files: FileTable::new(),
            providers: RwLock::new(HashMap::new()),
        };
        vfs.register(Arc::new(LocalFileSystem::new()));
        vfs
    }

    /// Registers (or replaces) the provider for its scheme.
    pub fn register(&self, provider: Arc<dyn FileSystemProvider>) {
        let mut providers = self
            .providers
            .write()
            .unwrap_or_else(|poison| poison.into_inner());
        providers.insert(provider.scheme().to_string(), provider);
    }

    /// Removes the provider of `scheme`, e.g. when its plugin unloads.
    pub fn unregister(&self, scheme: &str) -> bool {
        let mut providers = self
            .providers
            .write()
            .unwrap_or_else(|poison| poison.into_inner());
        providers.remove(scheme).is_some()
    }

    pub fn files(&self) -> &FileTable {
        &self.files
    }

    pub fn file_id(&self, path: &VfsPath) -> FileId {
        self.files.intern(path)
    }

    pub fn path(&self, id: FileId) -> Result<VfsPath> {
        self.files
            .path(id)
            .ok_or_else(|| Error::new("vfs.file-id.unknown").with("id", id.raw()))
    }

    pub fn provider(&self, path: &VfsPath) -> Result<Arc<dyn FileSystemProvider>> {
        let providers = self
            .providers
            .read()
            .unwrap_or_else(|poison| poison.into_inner());
        providers
            .get(path.scheme().as_str())
            .cloned()
            .ok_or_else(|| {
                Error::new("vfs.scheme.unsupported").with("scheme", path.scheme().as_str())
            })
    }

    pub fn metadata(&self, path: &VfsPath) -> Result<Metadata> {
        self.provider(path)?.metadata(path)
    }

    pub fn read(&self, path: &VfsPath) -> Result<Vec<u8>> {
        self.provider(path)?.read(path)
    }

    pub fn read_dir(&self, path: &VfsPath) -> Result<Vec<DirEntry>> {
        self.provider(path)?.read_dir(path)
    }

    pub fn write(&self, path: &VfsPath, bytes: &[u8]) -> Result<()> {
        self.provider(path)?.write(path, bytes)
    }

    /// Encodes normalized document text in its original format and writes it atomically.
    pub fn save_text(&self, path: &VfsPath, text: &str, format: &TextFormat) -> Result<()> {
        self.write(path, &encode_text(text, format)?)
    }

    pub fn create_dir_all(&self, path: &VfsPath) -> Result<()> {
        self.provider(path)?.create_dir_all(path)
    }

    pub fn delete(&self, path: &VfsPath) -> Result<()> {
        self.provider(path)?.delete(path)
    }

    /// Renames within one scheme; moving across providers is a copy the caller must perform.
    pub fn rename(&self, from: &VfsPath, to: &VfsPath) -> Result<()> {
        if from.scheme() != to.scheme() {
            return Err(Error::new("vfs.rename.cross-scheme")
                .with("from", from.to_string())
                .with("to", to.to_string()));
        }
        self.provider(from)?.rename(from, to)
    }
}

#[cfg(test)]
#[path = "vfs_test.rs"]
mod tests;
