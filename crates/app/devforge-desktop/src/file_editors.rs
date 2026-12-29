//! Editors plugins bring for files that are more than their text, such as notebooks: a UI module
//! shown in the file's tab instead of the text editor, which stays one click away.
//!
//! ```toml
//! [[extensions."org.devlive.devforge.platform.fileEditor"]]
//! id = "sample"
//! title = "editor.sample"       # what the button that shows it is called
//! extensions = [".sample"]
//! module = "ui/sample/index.js" # needs the `ui-module` permission
//! ```
//!
//! The page asks `fileEditors/list`, and again on `fileEditors/changed`. The first one that
//! takes a file's name shows it. The text stays the core's document: the module reads and
//! changes it, so that saving, undoing and unsaved changes work as for any file
//! (`FileEditorFile` in `frontend/plugin-ui/src/module.ts`).
//!
//! With `binary = true` it shows files that are not text instead, which have no document: the
//! module reads their bytes (`BinaryFile` there). Files with one of its `extensions` are taken
//! for such whatever their bytes look like; without `extensions` it takes any that is not text.
//! `textModule = "ui/sample/text.js"` names a second module that gives such a file's text, which is
//! what the AI reads of it (`ReadText` there, and [`crate::file_texts`]).

use std::sync::{Arc, OnceLock, RwLock};

use devforge_base::{PluginId, Result};
use devforge_protocol::Router;
use serde::{Deserialize, Serialize};

use crate::sessions::to_value;

/// The platform's extension point for editors of files.
pub const FILE_EDITOR_POINT: &str = "org.devlive.devforge.platform.fileEditor";
/// Sent to every window when plugins that contribute some come and go.
pub const CHANGED: &str = "fileEditors/changed";

/// A `fileEditor` extension.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Payload {
    pub id: String,
    /// A translation key of the plugin.
    pub title: String,
    /// The ends of the names of its files, in lower case; none for a `binary` one means any.
    #[serde(default)]
    pub extensions: Vec<String>,
    /// Shows files that are not text, by their bytes (`BinaryFile` in `module.ts`).
    #[serde(default)]
    pub binary: bool,
    /// A UI module under the plugin's `ui/` folder.
    pub module: String,
    /// A UI module that gives the text of its files (`ReadText` in `module.ts`).
    #[serde(
        default,
        rename = "textModule",
        skip_serializing_if = "Option::is_none"
    )]
    pub text: Option<String>,
}

/// What the page loads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FileEditorDef {
    pub plugin: PluginId,
    /// The plugin's version, so a new one's module is loaded afresh.
    pub version: String,
    #[serde(flatten)]
    pub payload: Payload,
}

type Listener = dyn Fn() + Send + Sync;

#[derive(Default)]
pub struct FileEditors {
    defs: RwLock<Vec<FileEditorDef>>,
    listener: OnceLock<Box<Listener>>,
}

impl std::fmt::Debug for FileEditors {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileEditors")
            .field("defs", &self.defs)
            .finish_non_exhaustive()
    }
}

impl FileEditors {
    /// Calls `listener` when what is contributed changes; set once.
    pub fn on_change(&self, listener: impl Fn() + Send + Sync + 'static) {
        let _ = self.listener.set(Box::new(listener));
    }

    fn change(&self, change: impl FnOnce(&mut Vec<FileEditorDef>)) {
        let changed = {
            let mut defs = self.defs.write().unwrap_or_else(|p| p.into_inner());
            let before = defs.clone();
            change(&mut defs);
            *defs != before
        };
        if changed && let Some(listener) = self.listener.get() {
            listener();
        }
    }

    pub fn add(&self, def: FileEditorDef) {
        self.change(|defs| {
            defs.retain(|d| d.plugin != def.plugin || d.payload.id != def.payload.id);
            defs.push(def);
        });
    }

    pub fn remove_plugin(&self, plugin: &PluginId) {
        self.change(|defs| defs.retain(|d| &d.plugin != plugin));
    }

    pub fn list(&self) -> Vec<FileEditorDef> {
        self.defs.read().unwrap_or_else(|p| p.into_inner()).clone()
    }

    /// Whether an editor of files that are not text is for the kind of the file at `path`.
    pub fn takes_bytes(&self, path: &std::path::Path) -> bool {
        let name = path.to_string_lossy().to_lowercase();
        let defs = self.defs.read().unwrap_or_else(|p| p.into_inner());
        defs.iter()
            .filter(|def| def.payload.binary)
            .any(|def| def.payload.extensions.iter().any(|end| name.ends_with(end)))
    }

    /// Whether an editor is for the kind of the file at `path`.
    pub fn takes(&self, path: &std::path::Path) -> bool {
        let name = path.to_string_lossy().to_lowercase();
        let defs = self.defs.read().unwrap_or_else(|p| p.into_inner());
        defs.iter()
            .any(|def| def.payload.extensions.iter().any(|end| name.ends_with(end)))
    }

    /// Whether one shows the bytes of any file.
    pub fn takes_any(&self) -> bool {
        let defs = self.defs.read().unwrap_or_else(|p| p.into_inner());
        defs.iter()
            .any(|def| def.payload.binary && def.payload.extensions.is_empty())
    }

    /// Adds the `fileEditors/list` request.
    pub fn serve(self: &Arc<Self>, router: &mut Router) -> Result<()> {
        let editors = Arc::clone(self);
        router.request("fileEditors/list", move |_params, _context| {
            to_value(&editors.list())
        })?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "file_editors_test.rs"]
mod tests;
