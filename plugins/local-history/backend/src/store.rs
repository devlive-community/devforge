//! Where snapshots are kept: their contents once each, by hash, compressed in `blobs/`, and what
//! each snapshot was (which file, when, why) in a SQLite database beside them.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use devforge_base::{Error, Result};
use devforge_store::open_database;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use sha2::{Digest, Sha256};

/// Why a snapshot was taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Label {
    /// The file as it was when opened in an editor.
    Open,
    /// The file as saved from its editor.
    Save,
    /// The file as it was just before an older snapshot replaced it.
    Restore,
    /// The file as it was when it was deleted.
    Delete,
}

impl Label {
    fn as_str(self) -> &'static str {
        match self {
            Label::Open => "open",
            Label::Save => "save",
            Label::Restore => "restore",
            Label::Delete => "delete",
        }
    }

    fn parse(text: &str) -> Label {
        match text {
            "open" => Label::Open,
            "restore" => Label::Restore,
            "delete" => Label::Delete,
            _ => Label::Save,
        }
    }
}

/// A snapshot of a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Entry {
    pub id: i64,
    /// Milliseconds since 1970.
    pub time: i64,
    pub label: Label,
    /// Bytes.
    pub size: i64,
}

/// A snapshot of a file somewhere under a folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Under {
    pub path: String,
    #[serde(flatten)]
    pub entry: Entry,
}

/// A name the user gave to a moment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Mark {
    pub id: i64,
    pub time: i64,
    pub name: String,
}

/// `folder` as the paths under it begin.
fn prefix(folder: &Path) -> String {
    let mut text = key(folder);
    if !text.ends_with(std::path::MAIN_SEPARATOR) {
        text.push(std::path::MAIN_SEPARATOR);
    }
    text
}

fn io(path: &Path, error: impl std::fmt::Display) -> Error {
    Error::new("history.io")
        .with("path", path.display().to_string())
        .with("reason", error.to_string())
}

fn db(error: rusqlite::Error) -> Error {
    Error::new("history.database").with("reason", error.to_string())
}

/// The key of a file in the database: its path as text, on Windows with one kind of slash.
fn key(path: &Path) -> String {
    let text = path.to_string_lossy();
    if cfg!(windows) {
        text.replace('/', "\\")
    } else {
        text.into_owned()
    }
}

/// The snapshots kept in a folder.
#[derive(Debug)]
pub struct Store {
    connection: Mutex<Connection>,
    blobs: PathBuf,
}

impl Store {
    /// Opens the store in `dir`, making it the first time.
    pub fn open(dir: &Path) -> Result<Store> {
        let blobs = dir.join("blobs");
        std::fs::create_dir_all(&blobs).map_err(|e| io(&blobs, e))?;
        let file = dir.join("history.db");
        let connection = open_database(&file, |setup| {
            setup.execute_batch(
                "CREATE TABLE IF NOT EXISTS snapshots (
                     id INTEGER PRIMARY KEY,
                     path TEXT NOT NULL,
                     time INTEGER NOT NULL,
                     hash TEXT NOT NULL,
                     size INTEGER NOT NULL,
                     label TEXT NOT NULL
                 );
                 CREATE INDEX IF NOT EXISTS snapshots_path ON snapshots (path, time);
                 CREATE INDEX IF NOT EXISTS snapshots_time ON snapshots (time);
                 CREATE TABLE IF NOT EXISTS marks (
                     id INTEGER PRIMARY KEY,
                     folder TEXT NOT NULL,
                     time INTEGER NOT NULL,
                     name TEXT NOT NULL
                 );",
            )
        })
        .and_then(|connection| {
            connection.pragma_update(None, "synchronous", "NORMAL")?;
            Ok(connection)
        })
        .map_err(db)?;
        Ok(Store {
            connection: Mutex::new(connection),
            blobs,
        })
    }

    fn connection(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.connection
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn blob(&self, hash: &str) -> PathBuf {
        self.blobs.join(&hash[..2]).join(hash)
    }

    /// Keeps `bytes` as a snapshot of `path` taken at `time` for `label`; its id, or `None` when
    /// the newest snapshot of the file already has them. That a file was deleted is always kept.
    pub fn record(
        &self,
        path: &Path,
        bytes: &[u8],
        label: Label,
        time: i64,
    ) -> Result<Option<i64>> {
        let hash = format!("{:x}", Sha256::digest(bytes));
        let connection = self.connection();
        let newest: Option<String> = connection
            .query_row(
                "SELECT hash FROM snapshots WHERE path = ?1 ORDER BY time DESC, id DESC LIMIT 1",
                params![key(path)],
                |row| row.get(0),
            )
            .optional()
            .map_err(db)?;
        if label != Label::Delete && newest.as_deref() == Some(hash.as_str()) {
            return Ok(None);
        }
        let blob = self.blob(&hash);
        if !blob.exists() {
            let dir = blob.parent().unwrap_or(&self.blobs);
            std::fs::create_dir_all(dir).map_err(|e| io(dir, e))?;
            let mut encoder =
                flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
            encoder.write_all(bytes).map_err(|e| io(&blob, e))?;
            let packed = encoder.finish().map_err(|e| io(&blob, e))?;
            // Written aside first: a blob is whole or missing.
            let partial = dir.join(format!("{hash}.{}.part", std::process::id()));
            std::fs::write(&partial, packed).map_err(|e| io(&partial, e))?;
            std::fs::rename(&partial, &blob).map_err(|e| io(&blob, e))?;
        }
        connection
            .execute(
                "INSERT INTO snapshots (path, time, hash, size, label) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    key(path),
                    time,
                    hash,
                    i64::try_from(bytes.len()).unwrap_or(i64::MAX),
                    label.as_str()
                ],
            )
            .map_err(db)?;
        Ok(Some(connection.last_insert_rowid()))
    }

    /// The snapshots of `path`, newest first.
    pub fn list(&self, path: &Path) -> Result<Vec<Entry>> {
        let connection = self.connection();
        let mut statement = connection
            .prepare(
                "SELECT id, time, label, size FROM snapshots WHERE path = ?1
                 ORDER BY time DESC, id DESC",
            )
            .map_err(db)?;
        let rows = statement
            .query_map(params![key(path)], |row| {
                Ok(Entry {
                    id: row.get(0)?,
                    time: row.get(1)?,
                    label: Label::parse(&row.get::<_, String>(2)?),
                    size: row.get(3)?,
                })
            })
            .map_err(db)?;
        rows.collect::<std::result::Result<Vec<_>, _>>().map_err(db)
    }

    /// The newest `limit` snapshots of the files under `folder`, newest first; only those of
    /// files being deleted when `deleted`.
    pub fn under(&self, folder: &Path, deleted: bool, limit: usize) -> Result<Vec<Under>> {
        let prefix = prefix(folder);
        let connection = self.connection();
        let mut statement = connection
            .prepare(
                "SELECT id, time, label, size, path FROM snapshots
                 WHERE substr(path, 1, length(?1)) = ?1 AND (NOT ?2 OR label = 'delete')
                 ORDER BY time DESC, id DESC LIMIT ?3",
            )
            .map_err(db)?;
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let rows = statement
            .query_map(params![prefix, deleted, limit], |row| {
                Ok(Under {
                    path: row.get(4)?,
                    entry: Entry {
                        id: row.get(0)?,
                        time: row.get(1)?,
                        label: Label::parse(&row.get::<_, String>(2)?),
                        size: row.get(3)?,
                    },
                })
            })
            .map_err(db)?;
        rows.collect::<std::result::Result<Vec<_>, _>>().map_err(db)
    }

    /// The snapshots of the files under `folder` deleted together at `time`.
    pub fn deleted_at(&self, folder: &Path, time: i64) -> Result<Vec<i64>> {
        let connection = self.connection();
        let mut statement = connection
            .prepare(
                "SELECT id FROM snapshots
                 WHERE time = ?2 AND label = 'delete' AND substr(path, 1, length(?1)) = ?1",
            )
            .map_err(db)?;
        let rows = statement
            .query_map(params![prefix(folder), time], |row| row.get(0))
            .map_err(db)?;
        rows.collect::<std::result::Result<Vec<_>, _>>().map_err(db)
    }

    /// The file or folder `from` is at `to` now, and its snapshots with it.
    pub fn moved(&self, from: &Path, to: &Path) -> Result<()> {
        let (from, to) = (key(from), key(to));
        self.connection()
            .execute(
                "UPDATE snapshots SET path = ?2 || substr(path, length(?1) + 1)
                 WHERE path = ?1 OR substr(path, 1, length(?1) + 1) = ?1 || ?3",
                params![from, to, std::path::MAIN_SEPARATOR_STR],
            )
            .map_err(db)?;
        Ok(())
    }

    /// Names the moment `time` in the history of the project at `folder`.
    pub fn mark(&self, folder: &Path, name: &str, time: i64) -> Result<i64> {
        let connection = self.connection();
        connection
            .execute(
                "INSERT INTO marks (folder, time, name) VALUES (?1, ?2, ?3)",
                params![key(folder), time, name],
            )
            .map_err(db)?;
        Ok(connection.last_insert_rowid())
    }

    /// The named moments of the project at `folder`, newest first.
    pub fn marks(&self, folder: &Path) -> Result<Vec<Mark>> {
        let connection = self.connection();
        let mut statement = connection
            .prepare(
                "SELECT id, time, name FROM marks WHERE folder = ?1 ORDER BY time DESC, id DESC",
            )
            .map_err(db)?;
        let rows = statement
            .query_map(params![key(folder)], |row| {
                Ok(Mark {
                    id: row.get(0)?,
                    time: row.get(1)?,
                    name: row.get(2)?,
                })
            })
            .map_err(db)?;
        rows.collect::<std::result::Result<Vec<_>, _>>().map_err(db)
    }

    /// The file and the bytes of snapshot `id`; `history.unknown` when there is none.
    pub fn content(&self, id: i64) -> Result<(PathBuf, Vec<u8>)> {
        let found: Option<(String, String)> = self
            .connection()
            .query_row(
                "SELECT path, hash FROM snapshots WHERE id = ?1",
                params![id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(db)?;
        let (path, hash) = found.ok_or_else(|| Error::new("history.unknown").with("id", id))?;
        let blob = self.blob(&hash);
        let packed = std::fs::read(&blob).map_err(|e| io(&blob, e))?;
        let mut bytes = Vec::new();
        flate2::read::ZlibDecoder::new(&packed[..])
            .read_to_end(&mut bytes)
            .map_err(|e| io(&blob, e))?;
        Ok((PathBuf::from(path), bytes))
    }

    /// Forgets snapshots taken before `before`, and all but the newest `keep` of each file;
    /// deletes the contents no snapshot has any more. Answers how many snapshots went.
    pub fn prune(&self, before: i64, keep: usize) -> Result<usize> {
        let connection = self.connection();
        let keep = i64::try_from(keep).unwrap_or(i64::MAX);
        connection
            .execute("DELETE FROM marks WHERE time < ?1", params![before])
            .map_err(db)?;
        let mut gone = connection
            .execute("DELETE FROM snapshots WHERE time < ?1", params![before])
            .map_err(db)?;
        gone += connection
            .execute(
                "DELETE FROM snapshots WHERE id IN (
                     SELECT id FROM (
                         SELECT id, ROW_NUMBER() OVER (PARTITION BY path ORDER BY time DESC, id DESC) AS n
                         FROM snapshots
                     ) WHERE n > ?1
                 )",
                params![keep],
            )
            .map_err(db)?;
        if gone == 0 {
            return Ok(0);
        }
        let mut statement = connection
            .prepare("SELECT DISTINCT hash FROM snapshots")
            .map_err(db)?;
        let kept: std::collections::HashSet<String> = statement
            .query_map([], |row| row.get(0))
            .map_err(db)?
            .collect::<std::result::Result<_, _>>()
            .map_err(db)?;
        let dirs = std::fs::read_dir(&self.blobs).map_err(|e| io(&self.blobs, e))?;
        for dir in dirs.flatten() {
            let Ok(files) = std::fs::read_dir(dir.path()) else {
                continue;
            };
            for file in files.flatten() {
                let name = file.file_name().to_string_lossy().into_owned();
                if !kept.contains(&name) {
                    let _ = std::fs::remove_file(file.path());
                }
            }
        }
        Ok(gone)
    }
}

#[cfg(test)]
#[path = "store_test.rs"]
mod tests;
