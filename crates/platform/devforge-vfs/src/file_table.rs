//! Interning of paths into stable [`FileId`]s.
//!
//! Ids are dense and never reused within a session: a deleted file keeps its id, and the same
//! path always maps back to it. That keeps ids safe to store in indexes and caches.

use std::collections::HashMap;
use std::sync::RwLock;

use devforge_base::FileId;

use crate::path::VfsPath;

#[derive(Debug, Default)]
struct Inner {
    paths: Vec<VfsPath>,
    ids: HashMap<VfsPath, FileId>,
}

/// Thread-safe, append-only mapping between paths and ids.
#[derive(Debug, Default)]
pub struct FileTable {
    inner: RwLock<Inner>,
}

impl FileTable {
    pub fn new() -> Self {
        Self::default()
    }

    /// The id of `path`, allocating one on first use.
    pub fn intern(&self, path: &VfsPath) -> FileId {
        if let Some(id) = self.lookup(path) {
            return id;
        }
        let mut inner = self
            .inner
            .write()
            .unwrap_or_else(|poison| poison.into_inner());
        if let Some(id) = inner.ids.get(path) {
            return *id;
        }
        let raw = u32::try_from(inner.paths.len()).expect("more than u32::MAX files");
        let id = FileId::new(raw);
        inner.paths.push(path.clone());
        inner.ids.insert(path.clone(), id);
        id
    }

    /// The id of `path` if it was interned before.
    pub fn lookup(&self, path: &VfsPath) -> Option<FileId> {
        let inner = self
            .inner
            .read()
            .unwrap_or_else(|poison| poison.into_inner());
        inner.ids.get(path).copied()
    }

    /// The path of an id handed out by this table.
    pub fn path(&self, id: FileId) -> Option<VfsPath> {
        let inner = self
            .inner
            .read()
            .unwrap_or_else(|poison| poison.into_inner());
        inner.paths.get(id.index()).cloned()
    }

    pub fn len(&self) -> usize {
        self.inner
            .read()
            .unwrap_or_else(|poison| poison.into_inner())
            .paths
            .len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
#[path = "file_table_test.rs"]
mod tests;
