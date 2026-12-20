//! Reports waiting to be sent, one file each.

use std::fs;
use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};

/// Sends a report of `kind` (`usage`, `crash`) to the telemetry service.
pub trait Upload: Send + Sync {
    fn send(&self, kind: &str, body: &[u8]) -> Result<()>;
}

/// A folder of reports: `<kind>-<ms>-<n>.json`.
#[derive(Debug, Clone)]
pub struct Spool {
    dir: PathBuf,
}

fn io_error(path: &Path, error: &std::io::Error) -> Error {
    Error::new("telemetry.io")
        .with("path", path.display().to_string())
        .with("reason", error.to_string())
}

impl Spool {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Keeps a report of `kind` made at `now_ms`.
    pub fn put(&self, kind: &str, body: &[u8], now_ms: u64) -> Result<PathBuf> {
        fs::create_dir_all(&self.dir).map_err(|e| io_error(&self.dir, &e))?;
        let mut n = 0;
        let file = loop {
            let file = self.dir.join(format!("{kind}-{now_ms}-{n}.json"));
            if !file.exists() {
                break file;
            }
            n += 1;
        };
        let temp = file.with_extension("tmp");
        fs::write(&temp, body).map_err(|e| io_error(&temp, &e))?;
        fs::rename(&temp, &file).map_err(|e| io_error(&file, &e))?;
        Ok(file)
    }

    /// The reports waiting, oldest first, with their kind.
    pub fn pending(&self) -> Vec<(String, PathBuf)> {
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        let mut found: Vec<(u64, String, PathBuf)> = entries
            .filter_map(|entry| {
                let path = entry.ok()?.path();
                let name = path
                    .file_name()?
                    .to_str()?
                    .strip_suffix(".json")?
                    .to_string();
                let mut parts = name.splitn(3, '-');
                let kind = parts.next()?.to_string();
                let at: u64 = parts.next()?.parse().ok()?;
                Some((at, kind, path))
            })
            .collect();
        found.sort();
        found
            .into_iter()
            .map(|(_, kind, path)| (kind, path))
            .collect()
    }

    /// Keeps at most `keep` reports, dropping the oldest.
    pub fn prune(&self, keep: usize) {
        let pending = self.pending();
        let excess = pending.len().saturating_sub(keep);
        for (_, path) in pending.into_iter().take(excess) {
            let _ = fs::remove_file(path);
        }
    }

    /// Forgets every report of `kind`.
    pub fn clear(&self, kind: &str) {
        for (found, path) in self.pending() {
            if found == kind {
                let _ = fs::remove_file(path);
            }
        }
    }
}

/// Sends the waiting reports of the kinds `allowed` says yes to, oldest first, removing each
/// once sent and those of other kinds; stops at the first that fails. Returns how many were
/// sent.
pub fn send_pending(
    spool: &Spool,
    upload: &dyn Upload,
    allowed: impl Fn(&str) -> bool,
) -> Result<usize> {
    let mut sent = 0;
    for (kind, path) in spool.pending() {
        if !allowed(&kind) {
            let _ = fs::remove_file(&path);
            continue;
        }
        let body = fs::read(&path).map_err(|e| io_error(&path, &e))?;
        upload.send(&kind, &body)?;
        let _ = fs::remove_file(&path);
        sent += 1;
    }
    Ok(sent)
}

#[cfg(test)]
#[path = "spool_test.rs"]
mod tests;
