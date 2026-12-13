//! Incremental computation over the files and the project model, on salsa.
//!
//! The inputs are each file the computation knows ([`SourceFile`]: its path and text) and the
//! project model ([`WorkspaceInput`]). Queries derive what they need from them and are computed
//! again only when what they read changed: a query that reads the project model and a file's
//! path, such as [`locate`], is not computed again when the file's text changes.
//!
//! A [`QueryHost`] owns the database and takes in changes: texts the VFS reports and the
//! project model. Reads go through a [`Snapshot`], on any thread; a change cancels the reads
//! in progress, which then return [`devforge_base::Error::cancelled`] to be retried on a new
//! snapshot. Language support adds its own queries (parsing, stubs, resolving) over the same
//! inputs, with the [`Db`] trait.

mod host;
mod inputs;
mod queries;

pub use host::{QueryDatabase, QueryHost, Snapshot};
pub use inputs::{SourceFile, WorkspaceInput};
pub use queries::{
    Dependencies, LineIndex, Location, ModuleName, dependencies, line_index, locate,
};

/// The database queries run on; language support adds its queries over it.
#[salsa::db]
pub trait Db: salsa::Database {}
