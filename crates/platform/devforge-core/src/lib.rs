//! Application core services built on the extension infrastructure.

mod app;
mod commands;
mod documents;
mod keymap;
mod menus;
mod trust;
mod undo;
mod when;

pub use app::{
    AppConfig, Application, LIFECYCLE, LifecycleEvent, PROJECT_MODEL_CHANGED, ProjectHandle,
    ProjectModelChanged,
};
pub use commands::{CommandHandler, CommandInfo, CommandRegistry};
pub use documents::{
    DOCUMENT_CHANGED, DocumentChange, DocumentId, DocumentManager, DocumentSnapshot, EditOrigin,
};
pub use keymap::{Conflict, KeyOs, KeySequence, Keymap, Keystroke, MAX_CHORD};
pub use menus::{ActionDef, GroupDef, MenuNode, MenuRegistry, Placement};
pub use trust::{TRUST_CHANGED, TrustChanged, TrustSource, TrustState, TrustStore};
pub use undo::{UndoManager, UndoableAction};
pub use when::{ContextKeys, WhenExpr};
