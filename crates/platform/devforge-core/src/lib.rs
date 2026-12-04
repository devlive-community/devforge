//! Application core services built on the extension infrastructure.

mod commands;
mod documents;
mod undo;
mod when;

pub use commands::{CommandHandler, CommandInfo, CommandRegistry};
pub use documents::{
    DOCUMENT_CHANGED, DocumentChange, DocumentId, DocumentManager, DocumentSnapshot, EditOrigin,
};
pub use undo::{UndoManager, UndoableAction};
pub use when::{ContextKeys, WhenExpr};
