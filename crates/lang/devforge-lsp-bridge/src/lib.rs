//! A client for language servers (the Language Server Protocol): the IDE's way to semantic
//! features of languages it has no native support for yet.
//!
//! - [`LanguageServer`] starts a server for a project folder and talks to it;
//! - [`SyncedDocument`] keeps a document the server knows in step with the editor's;
//! - [`features`] asks for completions, hovers and definitions and turns the answers, and the
//!   problems the server reports, into the editor's terms (UTF-16 offsets).
//!
//! It knows no language and no plugin: what to start for which files is the IDE's business.

pub mod client;
pub mod features;
pub mod lines;
pub mod sync;
pub mod uri;
pub mod wire;

pub use client::{LanguageServer, ServerCommand, ServerEvents, ServerOptions, Unheard};
pub use lines::{LineIndex, Position, Range};
pub use sync::{Change, SyncKind, SyncedDocument, sync_kind};
pub use uri::{file_path, file_uri};

#[cfg(test)]
mod fixture;
