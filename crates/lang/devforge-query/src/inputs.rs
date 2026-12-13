//! The inputs of the computation.

use std::sync::Arc;

use devforge_base::FileId;
use devforge_vfs::VfsPath;
use devforge_workspace::Project;

/// A file the computation knows: its id, path and text (none when it is gone, unreadable or
/// binary). Each field changes alone: a query reading the path stays valid when the text
/// changes.
#[salsa::input(debug)]
pub struct SourceFile {
    pub file: FileId,
    #[returns(ref)]
    pub path: VfsPath,
    #[returns(ref)]
    pub text: Option<Arc<str>>,
}

/// The project model, none before a project is imported.
#[salsa::input(singleton, debug)]
pub struct WorkspaceInput {
    #[returns(ref)]
    pub project: Option<Arc<Project>>,
}
