//! Rolling back to the previous version, kept in `.rollback/<id>@<version>` by the last update.
//!
//! The kept and the current version trade places, so the version rolled back from is kept in
//! turn. When both versions can change at runtime the files are swapped and the plugin is
//! updated at once; otherwise, or when the files are in use, a `rollback` action is recorded
//! in the journal and completes at the next start.

use std::fs;
use std::path::{Path, PathBuf};

use devforge_base::{Error, PluginId, Result};
use devforge_plugin_manifest::Manifest;

use super::{ChangeOutcome, PluginManager, UpdateFiles, not_found};
use crate::dynamic::{DynamicCheck, check_dynamic, check_dynamic_manifest};
use crate::journal::{Journal, PendingAction, PendingOp};
use crate::layout::PluginDirs;

/// A previous version kept for rollback.
#[derive(Debug, Clone, PartialEq)]
pub struct KeptVersion {
    pub manifest: Manifest,
    pub dir: PathBuf,
}

/// The kept version of `id`, if any. Directories whose manifest is unreadable or names another
/// plugin are skipped.
pub fn kept_version(dirs: &PluginDirs, id: &PluginId) -> Option<KeptVersion> {
    dirs.rollbacks(id).into_iter().rev().find_map(|dir| {
        let text = fs::read_to_string(dir.join("plugin.toml")).ok()?;
        let manifest = Manifest::parse(&text).ok()?;
        (manifest.id() == id).then_some(KeptVersion { manifest, dir })
    })
}

fn io_error(path: &Path, error: &std::io::Error) -> Error {
    Error::new("plugin.rollback.io")
        .with("path", path.display().to_string())
        .with("reason", error.to_string())
}

/// Renames done so far, undone in reverse order.
#[derive(Default)]
struct Moves(Vec<(PathBuf, PathBuf)>);

impl Moves {
    fn rename(&mut self, from: &Path, to: &Path) -> Result<()> {
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent).map_err(|e| io_error(parent, &e))?;
        }
        fs::rename(from, to).map_err(|e| io_error(to, &e))?;
        self.0.push((from.to_path_buf(), to.to_path_buf()));
        Ok(())
    }

    fn undo(self) {
        for (from, to) in self.0.into_iter().rev() {
            if let Err(error) = fs::rename(&to, &from) {
                tracing::error!(from = %to.display(), to = %from.display(), %error, "could not undo a rollback move");
            }
        }
    }
}

/// The kept and the current version trading places, once neither runs.
struct RollbackFiles<'a> {
    dirs: &'a PluginDirs,
    id: &'a PluginId,
    from: &'a semver::Version,
    to: &'a semver::Version,
    kept: &'a Path,
    moves: Moves,
    /// Whether moving the files failed.
    busy: bool,
}

impl UpdateFiles for RollbackFiles<'_> {
    fn apply(&mut self) -> Result<()> {
        let (dirs, id) = (self.dirs, self.id);
        let live = dirs.live(id);
        let staged = dirs.staged_of(id, self.to);
        let moves = &mut self.moves;
        let swapped = moves
            .rename(self.kept, &staged)
            .and_then(|()| moves.rename(&live, &dirs.rollback_of(id, self.from)))
            .and_then(|()| moves.rename(&staged, &live));
        if swapped.is_err() {
            std::mem::take(&mut self.moves).undo();
            self.busy = true;
        }
        swapped
    }

    fn undo(&mut self) {
        std::mem::take(&mut self.moves).undo();
    }
}

impl PluginManager {
    /// Brings back the kept version of `id`. `plugin.rollback.none` when there is none.
    pub fn rollback(
        &self,
        dirs: &PluginDirs,
        journal: &Journal,
        id: &PluginId,
    ) -> Result<ChangeOutcome> {
        let record = self.plugins.get(id).ok_or_else(|| not_found(id))?;
        let kept = kept_version(dirs, id)
            .ok_or_else(|| Error::new("plugin.rollback.none").with("plugin", id.as_str()))?;
        let from = record.manifest.plugin.version.clone();
        let to = kept.manifest.plugin.version.clone();
        let later = |reasons: Vec<Error>| -> Result<ChangeOutcome> {
            journal.prepare(PendingAction {
                id: id.clone(),
                op: PendingOp::Rollback {
                    from: from.clone(),
                    to: to.clone(),
                },
            })?;
            Ok(ChangeOutcome::RestartRequired { reasons })
        };

        let mut reasons = Vec::new();
        for check in [
            check_dynamic(&self.plugins, &self.extensions, id)?,
            check_dynamic_manifest(&self.plugins, &self.extensions, &kept.manifest),
        ] {
            if let DynamicCheck::RestartRequired { reasons: more, .. } = check {
                reasons.extend(more);
            }
        }
        if !reasons.is_empty() {
            return later(reasons);
        }

        let mut files = RollbackFiles {
            dirs,
            id,
            from: &from,
            to: &to,
            kept: &kept.dir,
            moves: Moves::default(),
            busy: false,
        };
        match self.update_with(kept.manifest, dirs.live(id), &mut files) {
            // Refused before anything stopped or moved.
            Ok(ChangeOutcome::RestartRequired { reasons }) => later(reasons),
            // The new files are in place, so a pending restart starts the kept version.
            Ok(outcome) => Ok(outcome),
            // Files in use (a program still running on some systems): finish at the next start.
            Err(problem) if files.busy => later(vec![
                Error::new("plugin.rollback.files-busy")
                    .with("plugin", id.as_str())
                    .caused_by(problem),
            ]),
            Err(error) => Err(error),
        }
    }
}

#[cfg(test)]
#[path = "rollback_test.rs"]
mod tests;
