//! Refactoring changes: what a refactoring (or a quick fix) wants to do across files, shown
//! before it is done and done as one.
//!
//! A [`ChangeSet`] holds text edits of files, each with the text it replaces so a file that
//! changed since is noticed, and files made, moved and deleted. A language works out the
//! changes and the conflicts only it can see (a name taken, a member hidden); this crate adds
//! the ones any change set can have ([`check`]), describes it for the preview ([`preview`]),
//! applies what the user kept as one ([`apply`]) and takes it back ([`Undo`]).

mod apply;
mod change;
mod preview;

pub use apply::{Before, Files, NetChange, Undo, apply};
pub use change::{
    Category, ChangeSet, Conflict, FileChange, Operation, Severity, TextChange, check,
};
pub use preview::{EditPreview, FilePreview, Preview, preview};

#[cfg(test)]
mod testing;
