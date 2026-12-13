//! The database, the host that changes its inputs, and snapshots that read it.

use std::collections::HashMap;
use std::panic::UnwindSafe;
use std::sync::Arc;

use devforge_base::{Error, FileId, Result};
use devforge_vfs::{Vfs, VfsChangeSet, VfsPath, decode_text};
use devforge_workspace::Project;
use salsa::Setter;

use crate::Db;
use crate::inputs::{SourceFile, WorkspaceInput};

/// A zero byte in a file's first bytes makes it binary: it has no text.
const BINARY_PROBE: usize = 8 * 1024;

/// The salsa database. A clone shares its storage: it is how snapshots read.
#[salsa::db]
#[derive(Clone, Default)]
pub struct QueryDatabase {
    storage: salsa::Storage<Self>,
}

impl std::fmt::Debug for QueryDatabase {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("QueryDatabase").finish_non_exhaustive()
    }
}

#[salsa::db]
impl salsa::Database for QueryDatabase {}

#[salsa::db]
impl Db for QueryDatabase {}

/// The files the database knows, by id.
type Files = Arc<HashMap<FileId, SourceFile>>;

/// Owns the database and changes its inputs. A change waits until the snapshots taken before
/// it are dropped; the reads they run meanwhile are cancelled.
#[derive(Debug)]
pub struct QueryHost {
    db: QueryDatabase,
    files: Files,
    workspace: WorkspaceInput,
    /// How files that are not UTF-8 and have no byte order mark are decoded.
    fallback_encoding: String,
}

impl Default for QueryHost {
    fn default() -> Self {
        Self::new("utf-8")
    }
}

impl QueryHost {
    /// A host decoding files without a byte order mark that are not UTF-8 as
    /// `fallback_encoding` (a WHATWG label).
    pub fn new(fallback_encoding: &str) -> Self {
        let db = QueryDatabase::default();
        let workspace = WorkspaceInput::new(&db, None);
        Self {
            db,
            files: Arc::default(),
            workspace,
            fallback_encoding: fallback_encoding.to_string(),
        }
    }

    pub fn db(&self) -> &QueryDatabase {
        &self.db
    }

    /// The input of `file`, if the database knows it.
    pub fn file(&self, file: FileId) -> Option<SourceFile> {
        self.files.get(&file).copied()
    }

    /// Sets the path and text of `file`, which the database knows from now on. A field set
    /// to what it holds is left alone, so that nothing reading it is computed again.
    pub fn set_file(&mut self, file: FileId, path: VfsPath, text: Option<Arc<str>>) -> SourceFile {
        if let Some(input) = self.file(file) {
            if *input.path(&self.db) != path {
                input.set_path(&mut self.db).to(path);
            }
            if *input.text(&self.db) != text {
                input.set_text(&mut self.db).to(text);
            }
            return input;
        }
        let input = SourceFile::new(&self.db, file, path, text);
        Arc::make_mut(&mut self.files).insert(file, input);
        input
    }

    /// Notes that `file` has no text any more (it was deleted).
    pub fn remove_file(&mut self, file: FileId) {
        if let Some(input) = self.file(file)
            && input.text(&self.db).is_some()
        {
            input.set_text(&mut self.db).to(None);
        }
    }

    /// Takes in what changed on disk: the texts of files created and changed are read through
    /// `vfs`, files deleted have none.
    pub fn apply_changes(&mut self, vfs: &Vfs, changes: &VfsChangeSet) {
        for path in changes.created.iter().chain(&changes.modified) {
            let file = vfs.file_id(path);
            let text = vfs.read(path).ok().and_then(|bytes| self.decode(&bytes));
            self.set_file(file, path.clone(), text);
        }
        for path in &changes.deleted {
            self.remove_file(vfs.file_id(path));
        }
    }

    /// The text of `bytes`, none when they are binary.
    pub fn decode(&self, bytes: &[u8]) -> Option<Arc<str>> {
        if bytes[..bytes.len().min(BINARY_PROBE)].contains(&0) {
            return None;
        }
        Some(Arc::from(decode_text(bytes, &self.fallback_encoding).text))
    }

    /// Sets the project model; none when no project is imported.
    pub fn set_project(&mut self, project: Option<Arc<Project>>) {
        if *self.workspace.project(&self.db) != project {
            self.workspace.set_project(&mut self.db).to(project);
        }
    }

    /// A view of the database as it is now, to read on any thread.
    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            db: self.db.clone(),
            files: Arc::clone(&self.files),
        }
    }
}

/// The database as it was when taken. Drop it soon: changes wait for it.
#[derive(Debug, Clone)]
pub struct Snapshot {
    db: QueryDatabase,
    files: Files,
}

impl Snapshot {
    pub fn file(&self, file: FileId) -> Option<SourceFile> {
        self.files.get(&file).copied()
    }

    /// What `read` computes; [`Error::cancelled`] when a change came meanwhile: take a new
    /// snapshot and read again.
    pub fn read<T>(&self, read: impl FnOnce(&QueryDatabase) -> T + UnwindSafe) -> Result<T> {
        salsa::Cancelled::catch(|| read(&self.db)).map_err(|_| Error::cancelled())
    }
}

#[cfg(test)]
#[path = "host_test.rs"]
mod tests;
