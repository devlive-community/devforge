//! The pending-actions journal: plugin changes that complete at the next start.
//!
//! `pending-actions.jsonl` is append-only. Each line is one transaction at one point in time:
//!
//! ```json
//! {"txid":"01JF…","op":"update","id":"org.devlive.devforge.maven","from":"1.4.1","to":"1.4.2","staged":"staging/…","state":"prepared","at":1733450000000}
//! ```
//!
//! A transaction moves `prepared → applying → committed` (or `rolledBack`), or from `prepared`
//! to `cancelled`; the last line of a txid is its state. Every line is flushed to disk before
//! the call returns. A torn last line (power loss mid-write) is ignored and cut off before
//! the next append. [`Journal::compact`] rewrites the file with only unfinished transactions.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::hash::{BuildHasher, RandomState};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use devforge_base::{Error, PluginId, Result};
use semver::Version;
use serde::{Deserialize, Serialize};

/// What happens at the next start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "op")]
pub enum PendingOp {
    /// Move the staged directory into place.
    Install {
        staged: PathBuf,
    },
    /// Replace version `from` with the staged `to`.
    Update {
        from: Version,
        to: Version,
        staged: PathBuf,
    },
    Uninstall,
    /// Bring back the kept version `to` (in `.rollback/`), keeping `from` in its place.
    Rollback {
        from: Version,
        to: Version,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingAction {
    pub id: PluginId,
    #[serde(flatten)]
    pub op: PendingOp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TxState {
    Prepared,
    /// Being applied; a start that finds this resumes or rolls back.
    Applying,
    Committed,
    RolledBack,
    /// Superseded or withdrawn before it was applied.
    Cancelled,
}

impl TxState {
    pub fn is_finished(self) -> bool {
        matches!(self, Self::Committed | Self::RolledBack | Self::Cancelled)
    }

    fn allows(self, next: Self) -> bool {
        use TxState as S;
        matches!(
            (self, next),
            (S::Prepared, S::Applying | S::Cancelled)
                | (S::Applying, S::Applying | S::Committed | S::RolledBack)
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transaction {
    pub txid: String,
    #[serde(flatten)]
    pub action: PendingAction,
    pub state: TxState,
    /// Milliseconds since the Unix epoch of this state.
    pub at: u64,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

const CROCKFORD: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// A time-ordered id: 10 characters of milliseconds and 16 of randomness (ULID layout).
pub fn new_txid() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let time = now_ms();
    let seed = RandomState::new();
    let random = (u128::from(seed.hash_one(COUNTER.fetch_add(1, Ordering::Relaxed))) << 64)
        | u128::from(seed.hash_one(time));
    let mut id = String::with_capacity(26);
    for shift in (0..10).rev() {
        id.push(char::from(CROCKFORD[((time >> (shift * 5)) & 31) as usize]));
    }
    for shift in (0..16).rev() {
        id.push(char::from(
            CROCKFORD[((random >> (shift * 5)) & 31) as usize],
        ));
    }
    id
}

fn io_error(path: &Path, error: &std::io::Error) -> Error {
    Error::new("plugin.journal.io")
        .with("path", path.display().to_string())
        .with("reason", error.to_string())
}

#[derive(Debug)]
pub struct Journal {
    path: PathBuf,
    lock: Mutex<()>,
}

impl Journal {
    /// The journal at `path`, e.g. `data_dir/devforge/plugins/pending-actions.jsonl`. The file
    /// is created on the first write.
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            lock: Mutex::new(()),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn lock(&self) -> MutexGuard<'_, ()> {
        self.lock.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Records `action` as prepared. Unfinished prepared actions on the same plugin are
    /// cancelled, since the latest request wins; they are returned so their staged files can
    /// be removed. An action already being applied cannot be superseded.
    pub fn prepare(&self, action: PendingAction) -> Result<(Transaction, Vec<Transaction>)> {
        let _guard = self.lock();
        let current = self.read()?;
        if let Some(busy) = current
            .iter()
            .find(|tx| tx.action.id == action.id && tx.state == TxState::Applying)
        {
            return Err(Error::new("plugin.journal.busy")
                .with("plugin", action.id.as_str())
                .with("txid", &*busy.txid));
        }
        let superseded: Vec<Transaction> = current
            .into_iter()
            .filter(|tx| tx.action.id == action.id && tx.state == TxState::Prepared)
            .map(|tx| Transaction {
                state: TxState::Cancelled,
                at: now_ms(),
                ..tx
            })
            .collect();
        let prepared = Transaction {
            txid: new_txid(),
            action,
            state: TxState::Prepared,
            at: now_ms(),
        };
        let mut lines = superseded.clone();
        lines.push(prepared.clone());
        self.append(&lines)?;
        Ok((prepared, superseded))
    }

    /// Moves `txid` to `state`.
    pub fn mark(&self, txid: &str, state: TxState) -> Result<Transaction> {
        let _guard = self.lock();
        let current = self
            .read()?
            .into_iter()
            .find(|tx| tx.txid == txid)
            .ok_or_else(|| Error::new("plugin.journal.unknown").with("txid", txid))?;
        if !current.state.allows(state) {
            return Err(Error::new("plugin.journal.invalid-transition")
                .with("txid", txid)
                .with("from", format!("{:?}", current.state))
                .with("to", format!("{state:?}")));
        }
        let next = Transaction {
            state,
            at: now_ms(),
            ..current
        };
        self.append(std::slice::from_ref(&next))?;
        Ok(next)
    }

    /// Every transaction with its latest state, in the order they were prepared.
    pub fn transactions(&self) -> Result<Vec<Transaction>> {
        let _guard = self.lock();
        self.read()
    }

    /// Transactions still to apply or to finish, in order.
    pub fn pending(&self) -> Result<Vec<Transaction>> {
        Ok(self
            .transactions()?
            .into_iter()
            .filter(|tx| !tx.state.is_finished())
            .collect())
    }

    /// The unfinished action on `plugin`, for "restart to complete" in the UI.
    pub fn pending_for(&self, plugin: &PluginId) -> Result<Option<Transaction>> {
        Ok(self
            .pending()?
            .into_iter()
            .rfind(|tx| &tx.action.id == plugin))
    }

    /// Rewrites the journal with only unfinished transactions; removes it when none are left.
    pub fn compact(&self) -> Result<()> {
        let _guard = self.lock();
        let pending: Vec<Transaction> = self
            .read()?
            .into_iter()
            .filter(|tx| !tx.state.is_finished())
            .collect();
        if pending.is_empty() {
            return match fs::remove_file(&self.path) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(io_error(&self.path, &e)),
            };
        }
        let temp = self.path.with_extension("jsonl.tmp");
        let mut file = File::create(&temp).map_err(|e| io_error(&temp, &e))?;
        for tx in &pending {
            file.write_all(&line(tx)?)
                .map_err(|e| io_error(&temp, &e))?;
        }
        file.sync_all().map_err(|e| io_error(&temp, &e))?;
        drop(file);
        fs::rename(&temp, &self.path).map_err(|e| io_error(&self.path, &e))?;
        sync_dir(&self.path);
        Ok(())
    }

    /// Reads and folds the file. A torn last line is ignored; any other bad line is an error.
    fn read(&self) -> Result<Vec<Transaction>> {
        let text = match fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(io_error(&self.path, &e)),
        };
        let complete = match text.iter().rposition(|&b| b == b'\n') {
            Some(end) => &text[..=end],
            None => &[][..],
        };
        let mut order: Vec<String> = Vec::new();
        let mut latest: BTreeMap<String, Transaction> = BTreeMap::new();
        for (index, raw) in complete.split(|&b| b == b'\n').enumerate() {
            if raw.is_empty() {
                continue;
            }
            let tx: Transaction = serde_json::from_slice(raw).map_err(|e| {
                Error::new("plugin.journal.corrupt")
                    .with("path", self.path.display().to_string())
                    .with("line", index + 1)
                    .with("reason", e.to_string())
            })?;
            if !latest.contains_key(&tx.txid) {
                order.push(tx.txid.clone());
            }
            latest.insert(tx.txid.clone(), tx);
        }
        Ok(order
            .into_iter()
            .filter_map(|txid| latest.remove(&txid))
            .collect())
    }

    /// Appends lines and flushes them to disk, first cutting off a torn last line.
    fn append(&self, transactions: &[Transaction]) -> Result<()> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(|e| io_error(parent, &e))?;
        }
        let mut file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&self.path)
            .map_err(|e| io_error(&self.path, &e))?;
        let mut existing = Vec::new();
        file.read_to_end(&mut existing)
            .map_err(|e| io_error(&self.path, &e))?;
        let keep = existing
            .iter()
            .rposition(|&b| b == b'\n')
            .map_or(0, |end| end + 1);
        if keep != existing.len() {
            tracing::warn!(path = %self.path.display(), "dropping a torn journal line");
            file.set_len(keep as u64)
                .map_err(|e| io_error(&self.path, &e))?;
        }
        file.seek(SeekFrom::Start(keep as u64))
            .map_err(|e| io_error(&self.path, &e))?;
        let mut bytes = Vec::new();
        for tx in transactions {
            bytes.extend(line(tx)?);
        }
        file.write_all(&bytes)
            .and_then(|()| file.sync_data())
            .map_err(|e| io_error(&self.path, &e))?;
        if keep == 0 {
            sync_dir(&self.path);
        }
        Ok(())
    }
}

fn line(tx: &Transaction) -> Result<Vec<u8>> {
    let mut bytes = serde_json::to_vec(tx)
        .map_err(|e| Error::new("plugin.journal.encode-failed").with("reason", e.to_string()))?;
    bytes.push(b'\n');
    Ok(bytes)
}

/// Makes a newly created or renamed file durable (best effort; not possible on Windows).
fn sync_dir(path: &Path) {
    #[cfg(unix)]
    if let Some(parent) = path.parent()
        && let Ok(dir) = File::open(parent)
    {
        let _ = dir.sync_all();
    }
    #[cfg(not(unix))]
    let _ = path;
}

#[cfg(test)]
#[path = "journal_test.rs"]
mod tests;
