//! Applies the pending-actions journal before any plugin is loaded.
//!
//! Each unfinished transaction is marked `applying`, carried out and marked `committed`; when
//! a step fails it is undone and marked `rolledBack`. Every step is a rename or a check that
//! can run again, so a start interrupted mid-way resumes an `applying` transaction from where
//! the files are:
//!
//! - install / update: the live directory moves to `.rollback/<id>@<old>` (replacing older
//!   kept versions), then the staged directory is renamed into place. Once the staged directory
//!   is gone, the live one must carry the expected id and version.
//! - uninstall: the live directory is renamed into `.trash/`, then deleted; kept versions go
//!   with it.
//! - rollback: the kept version moves from `.rollback/` to `staging/`, then installs like an
//!   update, which keeps the version it replaces.
//!
//! Afterwards the journal is compacted and leftovers are removed: half-unpacked and orphaned
//! staged directories, and `.trash/`.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use devforge_base::{Error, PluginId, Result};
use devforge_plugin_manager::{
    Journal, PendingOp, PluginDirs, Staging, Transaction, TxState, invalidate_snapshot,
};
use devforge_plugin_manifest::Manifest;
use semver::Version;

/// What [`apply_pending`] did.
#[derive(Debug, Default)]
pub struct PendingReport {
    pub committed: Vec<Transaction>,
    /// Transactions undone, each with the problem that stopped it.
    pub rolled_back: Vec<(Transaction, Error)>,
    /// Leftover directories removed.
    pub cleaned: usize,
}

/// Carries out every unfinished transaction of the journal in `dirs`. Only a journal that
/// cannot be read or written is an error; a change that fails is rolled back and reported.
pub fn apply_pending(dirs: &PluginDirs) -> Result<PendingReport> {
    let journal = Journal::new(dirs.journal());
    let mut report = PendingReport::default();
    for tx in journal.pending()? {
        let tx = if tx.state == TxState::Prepared {
            journal.mark(&tx.txid, TxState::Applying)?
        } else {
            tracing::info!(txid = %tx.txid, plugin = %tx.action.id, "resuming a pending action");
            tx
        };
        match apply(dirs, &tx) {
            Ok(()) => report
                .committed
                .push(journal.mark(&tx.txid, TxState::Committed)?),
            Err(problem) => {
                tracing::warn!(txid = %tx.txid, plugin = %tx.action.id, code = problem.code(), "pending action failed");
                let problem = match roll_back(dirs, &tx) {
                    Ok(()) => problem,
                    Err(undo) => undo.caused_by(problem),
                };
                report
                    .rolled_back
                    .push((journal.mark(&tx.txid, TxState::RolledBack)?, problem));
            }
        }
    }
    journal.compact()?;
    if !report.committed.is_empty() || !report.rolled_back.is_empty() {
        // The fingerprint notices changed manifests too; dropping the snapshot is cheap.
        invalidate_snapshot(dirs)?;
    }
    report.cleaned = clean(dirs, &journal)?;
    Ok(report)
}

fn io_error(path: &Path, error: &std::io::Error) -> Error {
    Error::new("bootstrap.io")
        .with("path", path.display().to_string())
        .with("reason", error.to_string())
}

fn apply(dirs: &PluginDirs, tx: &Transaction) -> Result<()> {
    let id = &tx.action.id;
    match &tx.action.op {
        PendingOp::Install { staged } => replace(dirs, id, None, None, staged),
        PendingOp::Update { from, to, staged } => replace(dirs, id, Some(from), Some(to), staged),
        PendingOp::Uninstall => uninstall(dirs, id, &tx.txid),
        PendingOp::Rollback { from, to } => {
            let kept = dirs.rollback_of(id, to);
            let staged = dirs.staged_of(id, to);
            if kept.exists() {
                rename(&kept, &staged)?;
            }
            replace(dirs, id, Some(from), Some(to), &staged)
        }
    }
}

/// Installs the staged directory as `id`, keeping the replaced version.
fn replace(
    dirs: &PluginDirs,
    id: &PluginId,
    from: Option<&Version>,
    to: Option<&Version>,
    staged: &Path,
) -> Result<()> {
    let staged = dirs.resolve_staged(staged)?;
    let live = dirs.live(id);
    if !staged.exists() {
        // Resumed after the rename: the live directory must be the new version.
        return read_manifest(&live, id, to).map(drop).map_err(|problem| {
            Error::new("bootstrap.pending.staged-missing")
                .with("plugin", id.as_str())
                .caused_by(problem)
        });
    }
    read_manifest(&staged, id, to)?;
    if live.exists() {
        let old = read_manifest(&live, id, None)
            .map(|manifest| manifest.plugin.version)
            .ok()
            .or_else(|| from.cloned());
        match old {
            Some(old) => keep(dirs, id, &live, &old)?,
            None => remove(&live)?,
        }
    }
    rename(&staged, &live)
}

/// Moves `live` to `.rollback/<id>@<old>`, dropping older kept versions.
fn keep(dirs: &PluginDirs, id: &PluginId, live: &Path, old: &Version) -> Result<()> {
    for kept in dirs.rollbacks(id) {
        remove(&kept)?;
    }
    rename(live, &dirs.rollback_of(id, old))
}

fn uninstall(dirs: &PluginDirs, id: &PluginId, txid: &str) -> Result<()> {
    let live = dirs.live(id);
    if live.exists() {
        let trash = dirs.trash().join(txid);
        rename(&live, &trash)?;
        // Removed at the end in any case; failing here leaves nothing half-done.
        let _ = fs::remove_dir_all(&trash);
    }
    for kept in dirs.rollbacks(id) {
        remove(&kept)?;
    }
    Ok(())
}

/// Undoes what [`apply`] may have done, leaving the previous version in place.
fn roll_back(dirs: &PluginDirs, tx: &Transaction) -> Result<()> {
    let id = &tx.action.id;
    let staged = match &tx.action.op {
        PendingOp::Install { staged } | PendingOp::Update { staged, .. } => staged,
        // The only step that can fail is the rename, which left everything in place.
        PendingOp::Uninstall => return Ok(()),
        PendingOp::Rollback { from, to } => {
            let live = dirs.live(id);
            let replaced = dirs.rollback_of(id, from);
            if !live.exists() && replaced.exists() {
                rename(&replaced, &live)?;
            }
            // The kept version goes back to be kept, not deleted.
            let staged = dirs.staged_of(id, to);
            if staged.exists() {
                rename(&staged, &dirs.rollback_of(id, to))?;
            }
            return Ok(());
        }
    };
    let live = dirs.live(id);
    if !live.exists()
        && let Some(kept) = dirs.rollbacks(id).pop()
    {
        rename(&kept, &live)?;
    }
    if let Ok(staged) = dirs.resolve_staged(staged)
        && staged.exists()
    {
        remove(&staged)?;
    }
    Ok(())
}

/// Reads `dir/plugin.toml` and checks it describes `id` (at `version`, when given).
fn read_manifest(dir: &Path, id: &PluginId, version: Option<&Version>) -> Result<Manifest> {
    let path = dir.join("plugin.toml");
    let text = fs::read_to_string(&path).map_err(|e| {
        Error::new("bootstrap.pending.manifest-unreadable")
            .with("path", path.display().to_string())
            .with("reason", e.to_string())
    })?;
    let manifest = Manifest::parse(&text)?;
    if manifest.id() != id {
        return Err(Error::new("bootstrap.pending.id-mismatch")
            .with("expected", id.as_str())
            .with("found", manifest.id().as_str()));
    }
    if let Some(version) = version
        && manifest.plugin.version != *version
    {
        return Err(Error::new("bootstrap.pending.version-mismatch")
            .with("plugin", id.as_str())
            .with("expected", version.to_string())
            .with("found", manifest.plugin.version.to_string()));
    }
    Ok(manifest)
}

fn rename(from: &Path, to: &Path) -> Result<()> {
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent).map_err(|e| io_error(parent, &e))?;
    }
    if to.exists() {
        remove(to)?;
    }
    fs::rename(from, to).map_err(|e| io_error(to, &e))?;
    sync_dir(to);
    Ok(())
}

fn remove(path: &Path) -> Result<()> {
    match fs::remove_dir_all(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(io_error(path, &e)),
    }
}

/// Removes half-unpacked and orphaned staged directories, and the trash. Files in `staging/`
/// (downloads in progress) are left alone.
fn clean(dirs: &PluginDirs, journal: &Journal) -> Result<usize> {
    let mut cleaned = Staging::new(dirs.staging()).clean_temporaries()?;
    let referenced: BTreeSet<PathBuf> = journal
        .pending()?
        .iter()
        .filter_map(|tx| match &tx.action.op {
            PendingOp::Install { staged } | PendingOp::Update { staged, .. } => {
                dirs.resolve_staged(staged).ok()
            }
            PendingOp::Rollback { to, .. } => Some(dirs.staged_of(&tx.action.id, to)),
            PendingOp::Uninstall => None,
        })
        .collect();
    if let Ok(listing) = fs::read_dir(dirs.staging()) {
        for entry in listing.flatten() {
            let path = entry.path();
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) && !referenced.contains(&path) {
                remove(&path)?;
                cleaned += 1;
            }
        }
    }
    let trash = dirs.trash();
    if trash.exists() {
        remove(&trash)?;
        cleaned += 1;
    }
    Ok(cleaned)
}

/// Makes a rename durable (best effort; not possible on Windows).
fn sync_dir(path: &Path) {
    #[cfg(unix)]
    if let Some(parent) = path.parent()
        && let Ok(dir) = fs::File::open(parent)
    {
        let _ = dir.sync_all();
    }
    #[cfg(not(unix))]
    let _ = path;
}

#[cfg(test)]
#[path = "pending_test.rs"]
mod tests;
