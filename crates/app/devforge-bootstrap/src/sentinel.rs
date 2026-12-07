//! The startup sentinel and safe mode.
//!
//! `data_dir/devforge/startup.lock` is held with an exclusive lock for the life of the process,
//! which also keeps a second instance from starting on the same data directory. It records
//! the start in progress:
//!
//! ```json
//! {"phase":"starting","failures":1,"loading":"org.devlive.devforge.maven"}
//! ```
//!
//! [`Sentinel::begin`] reads what the previous start left. A start still `starting` never
//! reached [`Sentinel::finish`]: it failed, and the plugin it was loading is the suspect.
//! After [`SAFE_MODE_AFTER`] failed starts in a row the IDE starts in safe mode, which loads
//! only the platform and bundled plugins that carry no third-party code
//! ([`loads_in_safe_mode`]).

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use devforge_base::{Error, PluginId, Result};
use devforge_plugin_manager::Origin;
use devforge_plugin_manifest::{Manifest, Runtime};
use serde::{Deserialize, Serialize};

/// Failed starts in a row after which the IDE starts in safe mode.
pub const SAFE_MODE_AFTER: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Phase {
    Starting,
    Started,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    phase: Phase,
    /// Failed starts in a row before this one.
    failures: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    loading: Option<PluginId>,
}

/// Why the IDE starts in safe mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SafeReason {
    /// `--safe-mode` on the command line, or chosen by the user.
    Requested,
    /// The previous starts failed.
    RepeatedFailures,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartupMode {
    Normal,
    Safe(SafeReason),
}

impl StartupMode {
    pub fn is_safe(self) -> bool {
        matches!(self, Self::Safe(_))
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StartupOptions {
    /// Start in safe mode whatever happened before.
    pub safe_mode: bool,
}

/// What [`Sentinel::begin`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartupCheck {
    pub mode: StartupMode,
    /// Failed starts in a row just before this one.
    pub failed_starts: u32,
    /// The plugin being loaded when the previous start failed: the UI offers to disable it.
    pub suspect: Option<PluginId>,
}

fn io_error(path: &Path, error: &std::io::Error) -> Error {
    Error::new("bootstrap.io")
        .with("path", path.display().to_string())
        .with("reason", error.to_string())
}

/// The sentinel of the running start; keep it alive until the process exits.
#[derive(Debug)]
pub struct Sentinel {
    path: PathBuf,
    file: Mutex<File>,
    record: Mutex<Record>,
}

impl Sentinel {
    /// The sentinel path under the application data directory.
    pub fn path_under(data_dir: &Path) -> PathBuf {
        data_dir.join("devforge").join("startup.lock")
    }

    /// Takes the lock, reads what the previous start left and records this one as starting.
    /// Another running instance makes this fail with `bootstrap.startup.running`.
    pub fn begin(path: PathBuf, options: StartupOptions) -> Result<(Self, StartupCheck)> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| io_error(parent, &e))?;
        }
        let mut file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&path)
            .map_err(|e| io_error(&path, &e))?;
        match file.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => {
                return Err(Error::new("bootstrap.startup.running")
                    .with("path", path.display().to_string()));
            }
            Err(TryLockError::Error(e)) => return Err(io_error(&path, &e)),
        }
        let mut text = Vec::new();
        file.read_to_end(&mut text)
            .map_err(|e| io_error(&path, &e))?;
        let previous = previous(&text);
        let (failed_starts, suspect) = match previous {
            Some(Record {
                phase: Phase::Starting,
                failures,
                loading,
            }) => (failures.saturating_add(1), loading),
            Some(Record {
                phase: Phase::Started,
                ..
            }) => (0, None),
            // A missing file is a first start; an unreadable one was cut short mid-write.
            None if text.is_empty() => (0, None),
            None => (1, None),
        };
        let mode = if options.safe_mode {
            StartupMode::Safe(SafeReason::Requested)
        } else if failed_starts >= SAFE_MODE_AFTER {
            StartupMode::Safe(SafeReason::RepeatedFailures)
        } else {
            StartupMode::Normal
        };
        if failed_starts > 0 {
            tracing::warn!(failed_starts, suspect = ?suspect, safe = mode.is_safe(), "previous start did not finish");
        }
        let sentinel = Self {
            path,
            file: Mutex::new(file),
            record: Mutex::new(Record {
                phase: Phase::Starting,
                failures: failed_starts,
                loading: None,
            }),
        };
        sentinel.save()?;
        Ok((
            sentinel,
            StartupCheck {
                mode,
                failed_starts,
                suspect,
            },
        ))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Records the plugin about to load (or none once it has), so a crash can be traced to it.
    pub fn loading(&self, plugin: Option<&PluginId>) -> Result<()> {
        self.update(|record| record.loading = plugin.cloned())
    }

    /// The start completed: the next start begins with a clean record.
    pub fn finish(&self) -> Result<()> {
        self.update(|record| {
            record.phase = Phase::Started;
            record.failures = 0;
            record.loading = None;
        })
    }

    fn update(&self, change: impl FnOnce(&mut Record)) -> Result<()> {
        {
            let mut record = self.record.lock().unwrap_or_else(|p| p.into_inner());
            if record.phase == Phase::Started {
                return Ok(());
            }
            change(&mut record);
        }
        self.save()
    }

    /// Rewrites the record in place; the file must stay the locked one. Flushing to disk is
    /// not needed: the sentinel guards against crashes of the process, not of the machine.
    fn save(&self) -> Result<()> {
        let record = self
            .record
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        let mut bytes = serde_json::to_vec(&record).map_err(|e| {
            Error::new("bootstrap.startup.encode-failed").with("reason", e.to_string())
        })?;
        bytes.push(b'\n');
        let mut file = self.file.lock().unwrap_or_else(|p| p.into_inner());
        file.seek(SeekFrom::Start(0))
            .and_then(|_| file.write_all(&bytes))
            .and_then(|()| file.set_len(bytes.len() as u64))
            .and_then(|()| file.flush())
            .map_err(|e| io_error(&self.path, &e))
    }
}

fn previous(text: &[u8]) -> Option<Record> {
    serde_json::from_slice(text).ok()
}

/// Whether a plugin loads in safe mode: bundled plugins that are native or carry no code
/// (declarative plugins, packs, language packs).
pub fn loads_in_safe_mode(manifest: &Manifest, origin: Origin) -> bool {
    origin == Origin::Bundled && matches!(manifest.plugin.runtime, None | Some(Runtime::Native))
}

#[cfg(test)]
#[path = "sentinel_test.rs"]
mod tests;
