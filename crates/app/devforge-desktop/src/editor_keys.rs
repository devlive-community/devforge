//! Ways to edit with the keyboard that plugins bring, such as those of other editors: a UI
//! module that gets every key pressed in a text editor before the editor does.
//!
//! ```toml
//! [[extensions."org.devlive.devforge.platform.editorKeys"]]
//! id = "sample"
//! module = "ui/keys/index.js"   # needs the `ui-module` permission
//! setting = "enabled"           # optional: a yes/no setting of the plugin that turns it on
//! ```
//!
//! The page asks `editorKeys/list` for those that are turned on, with the values of their
//! plugin's settings, and again on `editorKeys/changed` and when settings change. The first one
//! gets the keys. What its module is given and gives back is in `frontend/editor/src/keys.ts`.

use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock, RwLock};

use devforge_base::{PluginId, Result};
use devforge_protocol::Router;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::sessions::to_value;
use crate::settings::SettingsService;

/// The platform's extension point for keys of the editor.
pub const EDITOR_KEYS_POINT: &str = "org.devlive.devforge.platform.editorKeys";
/// Sent to every window when plugins that contribute some come and go.
pub const CHANGED: &str = "editorKeys/changed";

/// An `editorKeys` extension.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Payload {
    pub id: String,
    /// A UI module under the plugin's `ui/` folder.
    pub module: String,
    /// The plugin's setting that turns it on; always on without one.
    #[serde(default)]
    pub setting: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditorKeysDef {
    pub plugin: PluginId,
    pub version: String,
    pub payload: Payload,
}

/// What the page loads.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EditorKeysInfo {
    pub plugin: PluginId,
    pub id: String,
    pub module: String,
    /// The plugin's version, so a new one's module is loaded afresh.
    pub version: String,
    /// The plugin's settings, by their names in its manifest.
    pub settings: BTreeMap<String, Value>,
}

type Listener = dyn Fn() + Send + Sync;

#[derive(Default)]
pub struct EditorKeys {
    defs: RwLock<Vec<EditorKeysDef>>,
    listener: OnceLock<Box<Listener>>,
}

impl std::fmt::Debug for EditorKeys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EditorKeys")
            .field("defs", &self.defs)
            .finish_non_exhaustive()
    }
}

/// The settings of `plugin`, by their names in its manifest.
fn settings_of(settings: &SettingsService, plugin: &PluginId) -> BTreeMap<String, Value> {
    settings
        .values(&settings.keys_of(plugin))
        .into_iter()
        .map(|(key, value)| match key.split_once('.') {
            Some((_, name)) => (name.to_string(), value),
            None => (key, value),
        })
        .collect()
}

impl EditorKeys {
    /// Calls `listener` when what is contributed changes; set once.
    pub fn on_change(&self, listener: impl Fn() + Send + Sync + 'static) {
        let _ = self.listener.set(Box::new(listener));
    }

    fn changed(&self) {
        if let Some(listener) = self.listener.get() {
            listener();
        }
    }

    pub fn add(&self, def: EditorKeysDef) {
        {
            let mut defs = self.defs.write().unwrap_or_else(|p| p.into_inner());
            defs.retain(|d| d.plugin != def.plugin || d.payload.id != def.payload.id);
            defs.push(def);
        }
        self.changed();
    }

    pub fn remove_plugin(&self, plugin: &PluginId) {
        let removed = {
            let mut defs = self.defs.write().unwrap_or_else(|p| p.into_inner());
            let before = defs.len();
            defs.retain(|d| &d.plugin != plugin);
            defs.len() != before
        };
        if removed {
            self.changed();
        }
    }

    /// Those turned on in `settings`.
    pub fn list(&self, settings: &SettingsService) -> Vec<EditorKeysInfo> {
        let defs = self.defs.read().unwrap_or_else(|p| p.into_inner()).clone();
        defs.into_iter()
            .filter_map(|def| {
                let values = settings_of(settings, &def.plugin);
                let on = match &def.payload.setting {
                    Some(name) => values.get(name).and_then(Value::as_bool).unwrap_or(false),
                    None => true,
                };
                on.then_some(EditorKeysInfo {
                    plugin: def.plugin,
                    id: def.payload.id,
                    module: def.payload.module,
                    version: def.version,
                    settings: values,
                })
            })
            .collect()
    }

    /// Adds the `editorKeys/list` request.
    pub fn serve(
        self: &Arc<Self>,
        settings: &Arc<SettingsService>,
        router: &mut Router,
    ) -> Result<()> {
        let (keys, settings) = (Arc::clone(self), Arc::clone(settings));
        router.request("editorKeys/list", move |_params, _context| {
            to_value(&keys.list(&settings))
        })?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "editor_keys_test.rs"]
mod tests;
