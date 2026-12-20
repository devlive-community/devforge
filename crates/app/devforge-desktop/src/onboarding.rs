//! The first run, and moving settings between installations.
//!
//! The welcome window shows a wizard once: the packs of the catalog to start with (Java,
//! Spring, …, offered only while the catalog has a pack that is not installed), then the
//! platform's own steps (appearance) and those plugins contribute to
//! [`ONBOARDING_POINT`], each showing settings (of any plugin) with the settings page's
//! controls:
//!
//! ```toml
//! [[extensions."org.devlive.devforge.platform.onboarding"]]
//! id = "codeStyle"
//! title = "onboarding.codeStyle"          # a message of the plugin
//! description = "onboarding.codeStyleHint"
//! settings = ["java.indentSize", "java.useTabs"]
//! order = 50                              # smaller first; the platform's steps use 0–9
//! ```
//!
//! then importing settings and, when the build collects usage data, the question whether to
//! share it. The first welcome window to ask (`onboarding/state`) shows it; finishing (or
//! skipping) is kept in the app store. Settings and the keymap can be exported to a file
//! (`{ "schema": 1, "settings": {…}, "keymap": {…} }`) and imported from one (`settings/export`,
//! `settings/import`), in the wizard and from the File menu.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock, RwLock};

use devforge_base::{Error, PluginId, Result};
use devforge_plugin_manifest::Manifest;
use devforge_protocol::Router;
use devforge_store::rusqlite::params;
use devforge_store::{Migration, Store, sql_error};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::menus::Menus;
use crate::plugins::Plugins;
use crate::projects::Shell;
use crate::sessions::to_value;
use crate::settings::{Property, SettingsService};

pub const ONBOARDING_POINT: &str = "org.devlive.devforge.platform.onboarding";
const NAMESPACE: &str = "onboarding";
const MIGRATIONS: &[Migration] = &[Migration {
    version: 1,
    sql: "CREATE TABLE onboarding (
              step TEXT PRIMARY KEY NOT NULL,
              done INTEGER NOT NULL
          );",
}];
/// The step offering stacks (done once the user chose, here or before the wizard existed).
const STACKS: &str = "stacks";
/// The wizard as a whole.
const WIZARD: &str = "wizard";
/// The name a settings export is offered under.
const EXPORT_NAME: &str = "devforge-settings.json";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepDef {
    /// `<plugin>.<id>`.
    pub id: String,
    pub plugin: PluginId,
    /// Messages of the plugin.
    pub title: String,
    pub description: Option<String>,
    pub settings: Vec<String>,
    pub order: i32,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Payload {
    id: String,
    title: String,
    #[serde(default)]
    description: Option<String>,
    settings: Vec<String>,
    #[serde(default = "later")]
    order: i32,
}

fn later() -> i32 {
    50
}

/// An `onboarding` extension of `manifest`.
pub fn step_def(manifest: &Manifest, payload: &Value) -> Result<StepDef> {
    let plugin = manifest.id();
    let invalid = |reason: &str| {
        Error::new("plugin.extension.invalid")
            .with("plugin", plugin.as_str())
            .with("point", ONBOARDING_POINT)
            .with("reason", reason)
    };
    let payload: Payload =
        serde_json::from_value(payload.clone()).map_err(|e| invalid(&e.to_string()))?;
    if payload.id.is_empty() || payload.id.contains(char::is_whitespace) {
        return Err(invalid("an id without spaces"));
    }
    if payload.settings.is_empty() || payload.settings.iter().any(|k| k.trim().is_empty()) {
        return Err(invalid("at least one setting key"));
    }
    if payload.order < 10 {
        return Err(invalid(
            "an order of 10 or more; smaller ones are the platform's",
        ));
    }
    Ok(StepDef {
        id: format!("{plugin}.{}", payload.id),
        plugin: plugin.clone(),
        title: payload.title,
        description: payload.description,
        settings: payload.settings,
        order: payload.order,
    })
}

/// The steps plugins contributed (filled while plugins load, before the wizard exists).
#[derive(Debug, Default)]
pub struct Steps(RwLock<Vec<StepDef>>);

impl Steps {
    pub fn add(&self, step: StepDef) {
        let mut steps = self.0.write().unwrap_or_else(|p| p.into_inner());
        steps.retain(|s| s.id != step.id);
        steps.push(step);
    }

    pub fn remove_plugin(&self, plugin: &PluginId) {
        self.0
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .retain(|s| &s.plugin != plugin);
    }

    /// In order: smaller `order` first, then by id.
    pub fn list(&self) -> Vec<StepDef> {
        let mut steps = self.0.read().unwrap_or_else(|p| p.into_inner()).clone();
        steps.sort_by(|a, b| a.order.cmp(&b.order).then_with(|| a.id.cmp(&b.id)));
        steps
    }
}

/// A setting a step shows, with the plugin whose messages name it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StepProperty {
    pub plugin: PluginId,
    pub property: Property,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StepView {
    pub id: String,
    pub plugin: PluginId,
    pub title: String,
    pub description: Option<String>,
    pub properties: Vec<StepProperty>,
}

/// What an export file holds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Exported {
    pub schema: u32,
    #[serde(default)]
    pub settings: BTreeMap<String, Value>,
    #[serde(default)]
    pub keymap: BTreeMap<String, Vec<String>>,
}

/// What an import did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Imported {
    pub path: String,
    pub settings: usize,
    pub bindings: usize,
    /// Settings that were not taken.
    pub refused: Vec<String>,
}

/// What `onboarding/state` answers a welcome window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OnboardingState {
    /// Whether this window shows the wizard.
    pub wizard: bool,
    /// Whether the wizard starts with the catalog's packs.
    pub offer_stacks: bool,
}

pub struct Onboarding {
    store: Arc<Store>,
    plugins: Arc<Plugins>,
    settings: Arc<SettingsService>,
    menus: Arc<Menus>,
    steps: Arc<Steps>,
    claimed: AtomicBool,
    shell: OnceLock<Arc<dyn Shell>>,
}

impl std::fmt::Debug for Onboarding {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Onboarding").finish_non_exhaustive()
    }
}

impl Onboarding {
    pub fn new(
        platform: PluginId,
        store: Arc<Store>,
        plugins: Arc<Plugins>,
        settings: Arc<SettingsService>,
        menus: Arc<Menus>,
        steps: Arc<Steps>,
    ) -> Result<Self> {
        store.migrate(NAMESPACE, MIGRATIONS)?;
        let appearance = StepDef {
            id: format!("{platform}.appearance"),
            plugin: platform.clone(),
            title: "onboarding.appearance".to_string(),
            description: Some("onboarding.appearanceHint".to_string()),
            settings: vec![
                "appearance.theme".to_string(),
                "appearance.language".to_string(),
                "editor.fontSize".to_string(),
            ],
            order: 0,
        };
        steps.add(appearance);
        Ok(Self {
            store,
            plugins,
            settings,
            menus,
            steps,
            claimed: AtomicBool::new(false),
            shell: OnceLock::new(),
        })
    }

    pub fn set_shell(&self, shell: Arc<dyn Shell>) {
        let _ = self.shell.set(shell);
    }

    fn done(&self, step: &str) -> bool {
        self.store
            .with(|db| {
                db.query_row(
                    "SELECT done FROM onboarding WHERE step = ?1",
                    params![step],
                    |row| row.get::<_, bool>(0),
                )
                .or_else(|error| match error {
                    devforge_store::rusqlite::Error::QueryReturnedNoRows => Ok(false),
                    other => Err(other),
                })
                .map_err(|e| sql_error(&e))
            })
            .unwrap_or_else(|error| {
                tracing::warn!(code = error.code(), %error, "the onboarding state is unreadable");
                true
            })
    }

    fn mark(&self, step: &str) -> Result<()> {
        self.store.with(|db| {
            db.execute(
                "INSERT INTO onboarding (step, done) VALUES (?1, 1)
                 ON CONFLICT(step) DO UPDATE SET done = 1",
                params![step],
            )
            .map(|_| ())
            .map_err(|e| sql_error(&e))
        })
    }

    /// Whether the wizard has not been finished yet (other first-run questions wait for it).
    pub fn pending(&self) -> bool {
        !self.done(WIZARD)
    }

    /// Whether to offer the stacks now.
    pub fn should_offer(&self) -> bool {
        !self.done(STACKS) && !self.plugins.catalog_packs().is_empty()
    }

    /// What the calling welcome window shows: the wizard once per run, until it is finished.
    pub fn state(&self) -> OnboardingState {
        let wizard = self.pending() && !self.claimed.swap(true, Ordering::SeqCst);
        OnboardingState {
            wizard,
            offer_stacks: wizard && self.should_offer(),
        }
    }

    /// The steps in order, each with the settings it shows that exist now; steps with none are
    /// left out.
    pub fn steps(&self) -> Vec<StepView> {
        self.steps
            .list()
            .into_iter()
            .filter_map(|step| {
                let properties: Vec<StepProperty> = step
                    .settings
                    .iter()
                    .filter_map(|key| {
                        let (plugin, property) = self.settings.property(key)?;
                        Some(StepProperty { plugin, property })
                    })
                    .collect();
                (!properties.is_empty()).then_some(StepView {
                    id: step.id,
                    plugin: step.plugin,
                    title: step.title,
                    description: step.description,
                    properties,
                })
            })
            .collect()
    }

    /// The user finished (or skipped) the wizard, stacks included; not shown again.
    pub fn finish(&self) -> Result<()> {
        self.mark(STACKS)?;
        self.mark(WIZARD)
    }

    /// The user's settings and keymap, as an export file holds them.
    pub fn exported(&self) -> Exported {
        Exported {
            schema: 1,
            settings: self.settings.user_values(),
            keymap: self.menus.user_bindings(),
        }
    }

    /// Writes the export to `file`.
    pub fn export_to(&self, file: &std::path::Path) -> Result<()> {
        let text = serde_json::to_string_pretty(&self.exported())
            .map_err(|e| Error::new("settings.export.failed").with("reason", e.to_string()))?;
        std::fs::write(file, format!("{text}\n")).map_err(|e| {
            Error::new("settings.export.failed")
                .with("path", file.display().to_string())
                .with("reason", e.to_string())
        })
    }

    /// Takes the settings and keymap of the export in `file`; a keymap replaces the user's,
    /// settings are added to theirs.
    pub fn import_from(&self, file: &std::path::Path) -> Result<Imported> {
        let invalid = |reason: String| {
            Error::new("settings.import.invalid")
                .with("path", file.display().to_string())
                .with("reason", reason)
        };
        let bytes = std::fs::read(file).map_err(|e| invalid(e.to_string()))?;
        let exported: Exported =
            serde_json::from_slice(&bytes).map_err(|e| invalid(e.to_string()))?;
        if exported.schema != 1 {
            return Err(invalid(format!("schema {}", exported.schema)));
        }
        let count = exported.settings.len();
        let refused = self.settings.import(exported.settings)?;
        let bindings = exported.keymap.len();
        if bindings > 0 {
            self.menus.replace_bindings(exported.keymap)?;
        }
        Ok(Imported {
            path: file.display().to_string(),
            settings: count - refused.len(),
            bindings,
            refused,
        })
    }

    fn shell(&self) -> Result<&Arc<dyn Shell>> {
        self.shell
            .get()
            .ok_or_else(|| Error::new("plugins.no-shell"))
    }

    pub fn serve(self: &Arc<Self>, router: &mut Router) -> Result<()> {
        let this = Arc::clone(self);
        router.request("onboarding/state", move |_params, _context| {
            to_value(&this.state())
        })?;
        let this = Arc::clone(self);
        router.request("onboarding/steps", move |_params, _context| {
            to_value(&this.steps())
        })?;
        let this = Arc::clone(self);
        router.request("onboarding/finish", move |_params, _context| {
            this.finish()?;
            Ok(Value::Null)
        })?;
        let this = Arc::clone(self);
        router.request("settings/export", move |_params, _context| {
            match this.shell()?.save_file(EXPORT_NAME) {
                Some(file) => {
                    this.export_to(&file)?;
                    Ok(json!({ "path": file.display().to_string() }))
                }
                None => Ok(Value::Null),
            }
        })?;
        let this = Arc::clone(self);
        router.request("settings/import", move |_params, _context| {
            match this.shell()?.pick_file(None) {
                Some(file) => to_value(&this.import_from(&file)?),
                None => Ok(Value::Null),
            }
        })?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "onboarding_test.rs"]
mod tests;
