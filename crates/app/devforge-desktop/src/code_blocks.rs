//! Blocks of code in Markdown that a plugin draws instead of showing their text, such as
//! diagrams: in the preview of a Markdown file and in what the AI answers.
//!
//! ```toml
//! [[extensions."org.devlive.devforge.platform.codeBlock"]]
//! id = "sample"
//! languages = ["sample"]        # what follows the fence: ```sample
//! extensions = [".sample"]      # files that are one such block, drawn beside their text
//! module = "ui/sample/index.js" # needs the `ui-module` permission
//! ```
//!
//! The page asks `codeBlocks/list`, and again on `codeBlocks/changed`; the first one that takes
//! a language draws it. The module's `define` gives a function, not a component: it takes the
//! text and answers an element (`DrawBlock` in `frontend/plugin-ui/src/module.ts`).

use std::sync::{Arc, OnceLock, RwLock};

use devforge_base::{PluginId, Result};
use devforge_protocol::Router;
use serde::{Deserialize, Serialize};

use crate::sessions::to_value;

/// The platform's extension point for blocks of code that are drawn.
pub const CODE_BLOCK_POINT: &str = "org.devlive.devforge.platform.codeBlock";
/// Sent to every window when plugins that contribute some come and go.
pub const CHANGED: &str = "codeBlocks/changed";

/// A `codeBlock` extension.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Payload {
    pub id: String,
    /// The names of the block's language, in lower case.
    pub languages: Vec<String>,
    /// The ends of the names of files that are one such block, in lower case.
    #[serde(default)]
    pub extensions: Vec<String>,
    /// A UI module under the plugin's `ui/` folder.
    pub module: String,
}

/// What the page loads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CodeBlockDef {
    pub plugin: PluginId,
    /// The plugin's version, so a new one's module is loaded afresh.
    pub version: String,
    #[serde(flatten)]
    pub payload: Payload,
}

type Listener = dyn Fn() + Send + Sync;

#[derive(Default)]
pub struct CodeBlocks {
    defs: RwLock<Vec<CodeBlockDef>>,
    listener: OnceLock<Box<Listener>>,
}

impl std::fmt::Debug for CodeBlocks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CodeBlocks")
            .field("defs", &self.defs)
            .finish_non_exhaustive()
    }
}

impl CodeBlocks {
    /// Calls `listener` when what is contributed changes; set once.
    pub fn on_change(&self, listener: impl Fn() + Send + Sync + 'static) {
        let _ = self.listener.set(Box::new(listener));
    }

    fn change(&self, change: impl FnOnce(&mut Vec<CodeBlockDef>)) {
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

    pub fn add(&self, def: CodeBlockDef) {
        self.change(|defs| {
            defs.retain(|d| d.plugin != def.plugin || d.payload.id != def.payload.id);
            defs.push(def);
        });
    }

    pub fn remove_plugin(&self, plugin: &PluginId) {
        self.change(|defs| defs.retain(|d| &d.plugin != plugin));
    }

    pub fn list(&self) -> Vec<CodeBlockDef> {
        self.defs.read().unwrap_or_else(|p| p.into_inner()).clone()
    }

    /// Adds the `codeBlocks/list` request.
    pub fn serve(self: &Arc<Self>, router: &mut Router) -> Result<()> {
        let blocks = Arc::clone(self);
        router.request("codeBlocks/list", move |_params, _context| {
            to_value(&blocks.list())
        })?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "code_blocks_test.rs"]
mod tests;
