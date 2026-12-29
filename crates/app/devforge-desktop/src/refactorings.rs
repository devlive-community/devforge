//! Refactoring changes over the protocol: a change set (see [`devforge_refactor`]) shown before
//! it is done, done as one, and taken back.
//!
//! - `refactor/preview` (`{changeSet}`) → the [`Preview`]: each file's change, each edit's line
//!   before and after, and every conflict (the language's, those of any change set, and an
//!   open file with unsaved changes that would be moved or deleted: `refactor.unsaved`);
//! - `refactor/apply` (`{changeSet, exclude}`) → `{files}`: applies the change set without the
//!   changes and edits named in `exclude`. An open file is changed in its editor, left unsaved
//!   (one change, undone on its own as well); any other file is written. Errors:
//!   `refactor.conflicts`, or the first failure, after the changes before it were taken back;
//! - `refactor/undo` → `{files}`: takes the last applied change set back, when its files are as
//!   it left them (`refactor.undo-stale`); `refactor.nothing-to-undo` when there is none.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use devforge_base::{Error, Result};
use devforge_protocol::Router;
use devforge_refactor::{ChangeSet, Conflict, Files, Operation, Preview, Undo};
use serde::Deserialize;
use serde_json::json;

use crate::documents::Documents;
use crate::sessions::{from_value, lock, to_value};

/// How many applied change sets can be taken back.
const KEPT: usize = 20;

/// The project's files as a change set reaches them: an open file through its editor's text.
struct EditorFiles<'a>(&'a Documents);

fn io_error(code: &'static str, path: &Path, error: &std::io::Error) -> Error {
    Error::new(code)
        .with("path", path.display().to_string())
        .with("reason", error.to_string())
}

impl Files for EditorFiles<'_> {
    fn read(&self, path: &Path) -> Option<String> {
        self.0.text_of(path).or_else(|| self.0.disk_text(path))
    }

    fn exists(&self, path: &Path) -> bool {
        self.0.open_state(path).is_some() || path.symlink_metadata().is_ok()
    }

    fn write(&mut self, path: &Path, text: &str) -> Result<()> {
        if let Some((id, version, _)) = self.0.open_state(path) {
            return self.0.replace_text(id, version, text).map(|_| ());
        }
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)
                .map_err(|e| io_error("refactor.write-failed", path, &e))?;
        }
        let bytes = self.0.stored_bytes(path, text)?;
        std::fs::write(path, bytes).map_err(|e| io_error("refactor.write-failed", path, &e))
    }

    fn rename(&mut self, from: &Path, to: &Path) -> Result<()> {
        if let Some(folder) = to.parent() {
            std::fs::create_dir_all(folder)
                .map_err(|e| io_error("refactor.move-failed", to, &e))?;
        }
        // An open file takes what the change set wrote in its editor along (it had no other
        // unsaved changes: see `unsaved`), and its editor follows it.
        let open = open_under(self.0, from);
        for file in &open {
            if let Some((id, _, true)) = self.0.open_state(file) {
                self.0.save(id)?;
            }
        }
        std::fs::rename(from, to).map_err(|e| io_error("refactor.move-failed", from, &e))?;
        self.0.file_moved(from, to);
        for file in &open {
            let there = match file.strip_prefix(from) {
                Ok(rest) if !rest.as_os_str().is_empty() => to.join(rest),
                _ => to.to_path_buf(),
            };
            self.0.moved(file, &there)?;
        }
        Ok(())
    }

    fn delete(&mut self, path: &Path) -> Result<()> {
        self.0.files_deleting(&[path.to_path_buf()]);
        std::fs::remove_file(path).map_err(|e| io_error("refactor.delete-failed", path, &e))
    }
}

/// The open files at `path`: the file itself, or those in the folder.
fn open_under(documents: &Documents, path: &Path) -> Vec<PathBuf> {
    documents
        .open_documents()
        .into_iter()
        .map(|open| PathBuf::from(open.path))
        .filter(|file| file.starts_with(path))
        .collect()
}

/// Open files with unsaved changes that `set` would move or delete: their changes would be
/// lost with the file.
fn unsaved(set: &ChangeSet, documents: &Documents) -> Vec<Conflict> {
    set.changes
        .iter()
        .filter(|change| matches!(change.operation, Operation::Move { .. } | Operation::Delete))
        .flat_map(|change| open_under(documents, &change.path))
        .filter(|file| {
            documents
                .open_state(file)
                .is_some_and(|(_, _, dirty)| dirty)
        })
        .map(|file| Conflict::error("refactor.unsaved", &file))
        .collect()
}

/// The open files without unsaved changes.
fn clean(documents: &Documents) -> BTreeSet<PathBuf> {
    documents
        .open_documents()
        .into_iter()
        .map(|open| PathBuf::from(open.path))
        .filter(|path| matches!(documents.open_state(path), Some((_, _, false))))
        .collect()
}

/// Saves what `undo` tells was written into the editors of `clean` files: what runs next, a
/// build or a test, reads the disk. Files with changes of the user's stay unsaved.
fn save_again(documents: &Documents, clean: &BTreeSet<PathBuf>, undo: &Undo) {
    for path in undo.files().into_iter().filter(|path| clean.contains(path)) {
        if let Some((id, _, true)) = documents.open_state(&path)
            && let Err(error) = documents.save(id)
        {
            tracing::warn!(code = error.code(), %error, "a changed file was not saved");
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PreviewParams {
    change_set: ChangeSet,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ApplyParams {
    change_set: ChangeSet,
    #[serde(default)]
    exclude: BTreeSet<String>,
}

/// The refactoring service: change sets previewed, applied and taken back.
#[derive(Debug, Default)]
pub struct Refactorings {
    /// The change sets applied, newest last.
    applied: Mutex<Vec<Undo>>,
    /// One change set at a time.
    applying: Mutex<()>,
}

impl Refactorings {
    /// What the preview shows of `set`.
    pub fn preview(&self, documents: &Documents, mut set: ChangeSet) -> Preview {
        set.name_changes();
        let files = EditorFiles(documents);
        let mut shown =
            devforge_refactor::preview(&set, &|path| files.read(path), &|path| files.exists(path));
        shown.conflicts.extend(unsaved(&set, documents));
        shown
    }

    /// Applies `set` without what `exclude` names; the number of files it touched.
    pub fn apply(
        &self,
        documents: &Documents,
        mut set: ChangeSet,
        exclude: &BTreeSet<String>,
    ) -> Result<usize> {
        let _one = lock(&self.applying);
        set.name_changes();
        let mut kept = set.without(exclude);
        kept.conflicts.extend(unsaved(&kept, documents));
        let undo = devforge_refactor::apply(&kept, &mut EditorFiles(documents))?;
        let touched = undo.files().into_iter().collect::<BTreeSet<_>>().len();
        let mut applied = lock(&self.applied);
        applied.push(undo);
        if applied.len() > KEPT {
            applied.remove(0);
        }
        Ok(touched)
    }

    /// Applies `set` as a whole and hands back its undo instead of keeping it: for changes
    /// whose taking back someone else keeps (the agent's checkpoints).
    pub fn apply_kept_elsewhere(&self, documents: &Documents, mut set: ChangeSet) -> Result<Undo> {
        let _one = lock(&self.applying);
        set.name_changes();
        set.conflicts.extend(unsaved(&set, documents));
        let clean = clean(documents);
        let undo = devforge_refactor::apply(&set, &mut EditorFiles(documents))?;
        save_again(documents, &clean, &undo);
        Ok(undo)
    }

    /// Takes `undo` back. Errors: `refactor.undo-stale` (`path`) when a file changed since.
    pub fn undo_kept_elsewhere(&self, documents: &Documents, undo: &Undo) -> Result<()> {
        let _one = lock(&self.applying);
        let clean = clean(documents);
        undo.undo(&mut EditorFiles(documents))?;
        save_again(documents, &clean, undo);
        Ok(())
    }

    /// A file's text as a change set sees it: the editor's when open, else the disk's.
    pub fn read(documents: &Documents, path: &Path) -> Option<String> {
        EditorFiles(documents).read(path)
    }

    /// Takes the last applied change set back; the number of files it touched.
    pub fn undo(&self, documents: &Documents) -> Result<usize> {
        let _one = lock(&self.applying);
        let undo = lock(&self.applied)
            .pop()
            .ok_or_else(|| Error::new("refactor.nothing-to-undo"))?;
        match undo.undo(&mut EditorFiles(documents)) {
            Ok(()) => Ok(undo.files().into_iter().collect::<BTreeSet<_>>().len()),
            Err(error) => {
                // Kept, so the user can put the files back as they were and try again.
                lock(&self.applied).push(undo);
                Err(error)
            }
        }
    }

    pub fn serve(self: &Arc<Self>, documents: &Arc<Documents>, router: &mut Router) -> Result<()> {
        let (this, docs) = (Arc::clone(self), Arc::clone(documents));
        router.request("refactor/preview", move |params, _context| {
            let params: PreviewParams = from_value(params)?;
            to_value(&this.preview(&docs, params.change_set))
        })?;
        let (this, docs) = (Arc::clone(self), Arc::clone(documents));
        router.request("refactor/apply", move |params, _context| {
            let params: ApplyParams = from_value(params)?;
            let files = this.apply(&docs, params.change_set, &params.exclude)?;
            Ok(json!({ "files": files }))
        })?;
        let (this, docs) = (Arc::clone(self), Arc::clone(documents));
        router.request("refactor/undo", move |_params, _context| {
            Ok(json!({ "files": this.undo(&docs)? }))
        })?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "refactorings_test.rs"]
mod tests;
