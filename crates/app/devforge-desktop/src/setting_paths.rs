//! Settings that name a program or a folder of this computer.
//!
//! Such a setting has `"x-choices": "file"` (a program, or a folder it is in) or `"directory"`
//! in its schema. With `"x-detect": "<implementation>"` the plugin's code finds what there is:
//! it is asked `detect` with `{key, value, project?}` and answers `{choices: [{value, detail?}],
//! uses?, downloads?}`: what it found, the one it uses by itself first; what the setting's own
//! value comes to, null when nothing is there; and whether it downloads one when there is none.

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use devforge_base::{Error, PluginId, Result};
use devforge_protocol::Router;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::executions::TimedCaller;
use crate::projects::Shell;
use crate::sessions::from_value;
use crate::settings::SettingsService;

const DETECT: &str = "detect";
/// Finding programs may start some of them.
const TIMEOUT: Duration = Duration::from_secs(20);
const MAX_CHOICES: usize = 50;

pub struct SettingPaths {
    settings: Arc<SettingsService>,
    shell: Arc<dyn Shell>,
    caller: OnceLock<Box<TimedCaller>>,
}

impl std::fmt::Debug for SettingPaths {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SettingPaths").finish_non_exhaustive()
    }
}

impl SettingPaths {
    pub fn new(settings: Arc<SettingsService>, shell: Arc<dyn Shell>) -> Self {
        Self {
            settings,
            shell,
            caller: OnceLock::new(),
        }
    }

    /// How the code of plugins is reached; the first one set stays.
    pub fn set_caller(
        &self,
        caller: impl Fn(&PluginId, &str, &str, &Value, Duration) -> Result<Value>
        + Send
        + Sync
        + 'static,
    ) {
        let _ = self.caller.set(Box::new(caller));
    }

    /// What the plugin that declared the setting `key` finds for it, seen from `window`.
    pub fn detect(&self, window: &str, key: &str) -> Result<Value> {
        let (plugin, property) = self
            .settings
            .property(key)
            .ok_or_else(|| Error::new("settings.unknown-key").with("key", key))?;
        let Some(implementation) = property.schema["x-detect"].as_str() else {
            return Ok(json!({ "choices": [], "uses": null, "downloads": false }));
        };
        if let Some(program) = crate::ai_installed::PROGRAMS
            .iter()
            .find(|program| program.setting == key)
        {
            let choices: Vec<Value> = program
                .found()
                .iter()
                .map(|path| json!({ "value": path, "detail": null }))
                .collect();
            let uses = program.file(&self.settings);
            return Ok(json!({ "choices": choices, "uses": uses, "downloads": false }));
        }
        let caller = self
            .caller
            .get()
            .ok_or_else(|| Error::new("settings.detect.unavailable"))?;
        let project = self.shell.project_of(window);
        let args = json!({ "key": key, "value": property.value, "project": project });
        let answer = caller(&plugin, implementation, DETECT, &args, TIMEOUT)?;
        let choices: Vec<Value> = answer["choices"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|choice| choice["value"].as_str().is_some_and(|v| !v.is_empty()))
            .take(MAX_CHOICES)
            .map(|choice| {
                let detail = choice.get("detail").filter(|d| d.is_string());
                json!({ "value": choice["value"], "detail": detail })
            })
            .collect();
        Ok(json!({
            "choices": choices,
            "uses": answer["uses"].as_str(),
            "downloads": answer["downloads"] == true,
        }))
    }

    /// Adds `settings/detect` for `window` to `router`.
    pub fn serve(self: &Arc<Self>, window: &str, router: &mut Router) -> Result<()> {
        #[derive(Deserialize)]
        struct Args {
            key: String,
        }
        let (this, window) = (Arc::clone(self), window.to_string());
        router.request("settings/detect", move |params, _context| {
            let Args { key } = from_value(params)?;
            this.detect(&window, &key)
        })?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "setting_paths_test.rs"]
mod tests;
