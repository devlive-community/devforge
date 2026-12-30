//! SQLite storage for application and project state (settings, plugin state, task history,
//! workspace caches). Code indexes use their own storage engine and never live here.
//!
//! Each component owns a **namespace** and migrates its own tables, so plugins can add storage
//! without central coordination. Applied migrations are recorded per namespace; a database
//! written by a newer version than the running code is refused instead of being corrupted.

use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub use rusqlite;
use rusqlite::{
    Connection, ErrorCode, OptionalExtension, Transaction, TransactionBehavior, params,
};

use devforge_base::{Error, Result};

/// One schema step of a namespace. Versions start at 1 and increase by one.
#[derive(Debug, Clone, Copy)]
pub struct Migration {
    pub version: u32,
    pub sql: &'static str,
}

/// A thread-safe handle to one SQLite database.
#[derive(Debug)]
pub struct Store {
    connection: Mutex<Connection>,
}

/// How long one waits for others that use the same database.
const PATIENCE: Duration = Duration::from_secs(5);

/// Opens (creating if needed) the database file `path` in WAL mode and lets `setup` make its
/// tables, in one transaction. Several may do so at the same time, in one process or in many:
/// `setup` has to find out itself what is there already.
pub fn open_database(
    path: &Path,
    setup: impl FnOnce(&Connection) -> rusqlite::Result<()>,
) -> rusqlite::Result<Connection> {
    let mut connection = Connection::open(path)?;
    connection.busy_timeout(PATIENCE)?;
    use_wal(&connection)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    setup(&transaction)?;
    transaction.commit()?;
    Ok(connection)
}

/// Changing the mode of a new database needs it alone, and SQLite answers "locked" at once
/// where waiting could never end for two that both read already. Trying again does end.
fn use_wal(connection: &Connection) -> rusqlite::Result<()> {
    let until = Instant::now() + PATIENCE;
    loop {
        match connection.pragma_update(None, "journal_mode", "WAL") {
            Err(error)
                if matches!(
                    error.sqlite_error_code(),
                    Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked)
                ) && Instant::now() < until =>
            {
                std::thread::sleep(Duration::from_millis(10));
            }
            done => return done,
        }
    }
}

/// Maps a SQLite error to `store.failed`, keeping the message for diagnostics.
pub fn sql_error(error: &rusqlite::Error) -> Error {
    Error::new("store.failed").with("reason", error.to_string())
}

impl Store {
    /// Opens (creating if needed) a database file in WAL mode.
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|err| {
                Error::new("store.open-failed")
                    .with("path", path.display().to_string())
                    .with("reason", err.to_string())
            })?;
        }
        let connection = Connection::open(path).map_err(|err| {
            Error::new("store.open-failed")
                .with("path", path.display().to_string())
                .with("reason", err.to_string())
        })?;
        Self::configure(connection, true)
    }

    /// A private in-memory database (tests, headless tools).
    pub fn in_memory() -> Result<Self> {
        let connection = Connection::open_in_memory().map_err(|err| sql_error(&err))?;
        Self::configure(connection, false)
    }

    fn configure(connection: Connection, wal: bool) -> Result<Self> {
        connection
            .busy_timeout(PATIENCE)
            .map_err(|err| sql_error(&err))?;
        if wal {
            use_wal(&connection).map_err(|err| sql_error(&err))?;
            connection
                .pragma_update(None, "synchronous", "NORMAL")
                .map_err(|err| sql_error(&err))?;
        }
        connection
            .pragma_update(None, "foreign_keys", "ON")
            .map_err(|err| sql_error(&err))?;
        connection
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS store_migrations (
                     namespace TEXT PRIMARY KEY,
                     version   INTEGER NOT NULL
                 );",
            )
            .map_err(|err| sql_error(&err))?;
        Ok(Self {
            connection: Mutex::new(connection),
        })
    }

    fn lock(&self) -> MutexGuard<'_, Connection> {
        self.connection
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    /// The schema version of `namespace` (0 when never migrated).
    pub fn schema_version(&self, namespace: &str) -> Result<u32> {
        self.lock()
            .query_row(
                "SELECT version FROM store_migrations WHERE namespace = ?1",
                params![namespace],
                |row| row.get(0),
            )
            .optional()
            .map(Option::unwrap_or_default)
            .map_err(|err| sql_error(&err))
    }

    /// Applies the pending migrations of `namespace`, all in one transaction.
    pub fn migrate(&self, namespace: &str, migrations: &[Migration]) -> Result<()> {
        for (index, migration) in migrations.iter().enumerate() {
            let expected = u32::try_from(index + 1).unwrap_or(u32::MAX);
            if migration.version != expected {
                return Err(Error::new("store.migration.out-of-order")
                    .with("namespace", namespace)
                    .with("version", migration.version));
            }
        }
        let latest = u32::try_from(migrations.len()).unwrap_or(u32::MAX);
        self.transaction(|tx| {
            let current: u32 = tx
                .query_row(
                    "SELECT version FROM store_migrations WHERE namespace = ?1",
                    params![namespace],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|err| sql_error(&err))?
                .unwrap_or_default();
            if current > latest {
                return Err(Error::new("store.schema.too-new")
                    .with("namespace", namespace)
                    .with("found", current)
                    .with("supported", latest));
            }
            for migration in &migrations[current as usize..] {
                tx.execute_batch(migration.sql).map_err(|err| {
                    Error::new("store.migration.failed")
                        .with("namespace", namespace)
                        .with("version", migration.version)
                        .with("reason", err.to_string())
                })?;
            }
            tx.execute(
                "INSERT INTO store_migrations(namespace, version) VALUES (?1, ?2)
                 ON CONFLICT(namespace) DO UPDATE SET version = excluded.version",
                params![namespace, latest],
            )
            .map_err(|err| sql_error(&err))?;
            Ok(())
        })
    }

    /// Runs `work` with the connection.
    pub fn with<T>(&self, work: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        work(&self.lock())
    }

    /// Runs `work` in a transaction that commits when it returns `Ok` and rolls back otherwise.
    /// It may write from its start: one that only read until then is refused once another wrote.
    pub fn transaction<T>(&self, work: impl FnOnce(&Transaction<'_>) -> Result<T>) -> Result<T> {
        let mut connection = self.lock();
        let tx = connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|err| sql_error(&err))?;
        let value = work(&tx)?;
        tx.commit().map_err(|err| sql_error(&err))?;
        Ok(value)
    }
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
