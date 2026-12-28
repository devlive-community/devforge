//! How open files are stored: the page shows a file's encoding and line separators, reads it
//! again as another encoding, or converts it. The encoding a user chose for a file is
//! remembered, since the file itself does not say it.
//!
//! - `document/reopen` (`{id, encoding}`): reads the file again as `encoding`; refused with
//!   `document.dirty` while it has unsaved changes.
//! - `document/convert` (`{id, encoding?, bom?, lineSeparator?}`): saves the document stored
//!   that way from now on; fails with `vfs.encoding.unmappable`, changing nothing, when the
//!   encoding cannot hold its text.
//!
//! The windows hear [`FORMAT`] (`{id, format, lossy}`) when either changed.

use std::sync::Arc;

use devforge_base::Result;
use devforge_core::DocumentId;
use devforge_protocol::Router;
use devforge_store::rusqlite::{OptionalExtension, params};
use devforge_store::{Migration, Store, sql_error};
use devforge_vfs::{LineSeparator, VfsPath};
use serde::Deserialize;
use serde_json::Value;

use crate::documents::Documents;
use crate::sessions::from_value;

/// Sent to every session when a document is stored another way: `{id, format, lossy}`.
pub const FORMAT: &str = "document/format";

const NAMESPACE: &str = "file-formats";

const MIGRATIONS: &[Migration] = &[Migration {
    version: 1,
    sql: "CREATE TABLE chosen_encodings (
              path     TEXT PRIMARY KEY,
              encoding TEXT NOT NULL
          );",
}];

/// The encodings users chose for files.
#[derive(Debug)]
pub struct ChosenEncodings {
    store: Arc<Store>,
}

impl ChosenEncodings {
    pub fn new(store: Arc<Store>) -> Result<Self> {
        store.migrate(NAMESPACE, MIGRATIONS)?;
        Ok(Self { store })
    }

    pub fn get(&self, path: &VfsPath) -> Option<String> {
        self.store
            .with(|db| {
                db.query_row(
                    "SELECT encoding FROM chosen_encodings WHERE path = ?1",
                    params![path.to_string()],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|e| sql_error(&e))
            })
            .ok()
            .flatten()
    }

    pub fn forget(&self, path: &VfsPath) -> Result<()> {
        self.store.with(|db| {
            db.execute(
                "DELETE FROM chosen_encodings WHERE path = ?1",
                params![path.to_string()],
            )
            .map(drop)
            .map_err(|e| sql_error(&e))
        })
    }

    pub fn set(&self, path: &VfsPath, encoding: &str) -> Result<()> {
        self.store.transaction(|tx| {
            tx.execute(
                "INSERT INTO chosen_encodings (path, encoding) VALUES (?1, ?2)
                 ON CONFLICT(path) DO UPDATE SET encoding = ?2",
                params![path.to_string(), encoding],
            )
            .map(drop)
            .map_err(|e| sql_error(&e))
        })
    }
}

#[derive(Debug, Deserialize)]
struct ReopenParams {
    id: DocumentId,
    encoding: String,
}

/// What to change of how a document is stored; what is left out stays.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Conversion {
    pub encoding: Option<String>,
    pub bom: Option<bool>,
    pub line_separator: Option<LineSeparator>,
}

#[derive(Debug, Deserialize)]
struct ConvertParams {
    id: DocumentId,
    #[serde(flatten)]
    conversion: Conversion,
}

pub fn serve(documents: &Arc<Documents>, router: &mut Router) -> Result<()> {
    let this = Arc::clone(documents);
    router.request("document/reopen", move |params, _context| {
        let params: ReopenParams = from_value(params)?;
        this.reopen_as(params.id, &params.encoding)?;
        Ok(Value::Null)
    })?;
    let this = Arc::clone(documents);
    router.request("document/convert", move |params, _context| {
        let params: ConvertParams = from_value(params)?;
        this.convert(params.id, &params.conversion)?;
        Ok(Value::Null)
    })?;
    Ok(())
}

#[cfg(test)]
#[path = "file_formats_test.rs"]
mod tests;
