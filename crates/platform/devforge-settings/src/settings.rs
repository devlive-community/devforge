//! The settings store.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, RwLock, RwLockReadGuard, RwLockWriteGuard};

use devforge_base::{Error, PluginId, Result};
use devforge_ext::{MessageBus, Scope, Topic};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::schema::validate;

/// Value sources, lowest priority first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Layer {
    Default,
    User,
    Project,
    /// Managed by an administrator; locks the keys it sets.
    Policy,
}

const WRITABLE: [Layer; 3] = [Layer::User, Layer::Project, Layer::Policy];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsChanged {
    pub keys: Vec<String>,
}

pub const SETTINGS_CHANGED: Topic<SettingsChanged> = Topic::new("platform.settingsChanged");

/// Where a key's value comes from, for the settings UI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Inspection {
    pub key: String,
    pub owner: Option<PluginId>,
    pub effective: Value,
    pub source: Layer,
    pub locked: bool,
    /// Stored values per layer, including ones that fail validation.
    pub layers: BTreeMap<Layer, Value>,
    /// Layers whose stored value is ignored because it fails validation.
    pub invalid: Vec<Layer>,
}

#[derive(Debug)]
struct Declaration {
    owner: PluginId,
    schema: Value,
}

#[derive(Debug, Default)]
struct State {
    declarations: BTreeMap<String, Declaration>,
    /// Stored values per writable layer. Keys without a declaration are kept, since the plugin
    /// declaring them may load later.
    layers: BTreeMap<Layer, BTreeMap<String, Value>>,
}

impl State {
    fn valid(&self, key: &str, value: &Value) -> bool {
        self.declarations
            .get(key)
            .is_some_and(|decl| validate(&decl.schema, value).is_ok())
    }

    fn resolve(&self, key: &str) -> Option<(Value, Layer)> {
        for layer in WRITABLE.iter().rev() {
            if let Some(value) = self.layers.get(layer).and_then(|values| values.get(key))
                && self.valid(key, value)
            {
                return Some((value.clone(), *layer));
            }
        }
        self.declarations.get(key).map(|decl| {
            (
                decl.schema.get("default").cloned().unwrap_or(Value::Null),
                Layer::Default,
            )
        })
    }

    fn snapshot(&self, keys: &BTreeSet<String>) -> BTreeMap<String, Option<Value>> {
        keys.iter()
            .map(|key| (key.clone(), self.resolve(key).map(|(value, _)| value)))
            .collect()
    }
}

pub struct Settings {
    state: RwLock<State>,
    bus: Arc<MessageBus>,
}

impl std::fmt::Debug for Settings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Settings").finish_non_exhaustive()
    }
}

impl Settings {
    pub fn new(bus: Arc<MessageBus>) -> Arc<Self> {
        Arc::new(Self {
            state: RwLock::new(State::default()),
            bus,
        })
    }

    fn read(&self) -> RwLockReadGuard<'_, State> {
        self.state.read().unwrap_or_else(|p| p.into_inner())
    }

    fn write(&self) -> RwLockWriteGuard<'_, State> {
        self.state.write().unwrap_or_else(|p| p.into_inner())
    }

    /// Applies `change` and publishes the keys whose effective value changed.
    fn mutate<T>(
        &self,
        affected: &BTreeSet<String>,
        change: impl FnOnce(&mut State) -> Result<T>,
    ) -> Result<T> {
        let (result, changed) = {
            let mut state = self.write();
            let before = state.snapshot(affected);
            let result = change(&mut state)?;
            let after = state.snapshot(affected);
            let changed: Vec<String> = affected
                .iter()
                .filter(|key| before.get(*key) != after.get(*key))
                .cloned()
                .collect();
            (result, changed)
        };
        if !changed.is_empty() {
            let _ = self
                .bus
                .publish(&SETTINGS_CHANGED, &SettingsChanged { keys: changed });
        }
        Ok(result)
    }

    /// Declares the keys of `section` from an object schema's `properties`; they are removed
    /// again when `scope` is disposed. Defaults must satisfy their own schema.
    pub fn declare(
        self: &Arc<Self>,
        owner: &PluginId,
        scope: &Scope,
        section: &str,
        schema: &Value,
    ) -> Result<()> {
        let properties = schema
            .get("properties")
            .and_then(Value::as_object)
            .ok_or_else(|| Error::new("settings.schema.invalid").with("section", section))?;
        let keys: BTreeSet<String> = properties
            .keys()
            .map(|name| format!("{section}.{name}"))
            .collect();
        self.mutate(&keys, |state| {
            for key in &keys {
                if let Some(existing) = state.declarations.get(key) {
                    return Err(Error::new("settings.key.duplicate")
                        .with("key", &**key)
                        .with("owner", existing.owner.as_str()));
                }
            }
            for (name, property) in properties {
                if let Some(default) = property.get("default") {
                    validate(property, default).map_err(|cause| {
                        Error::new("settings.schema.invalid-default")
                            .with("key", format!("{section}.{name}"))
                            .caused_by(cause)
                    })?;
                }
            }
            for (name, property) in properties {
                state.declarations.insert(
                    format!("{section}.{name}"),
                    Declaration {
                        owner: owner.clone(),
                        schema: property.clone(),
                    },
                );
            }
            Ok(())
        })?;
        let weak = Arc::downgrade(self);
        scope.on_dispose(section, move || {
            if let Some(settings) = weak.upgrade() {
                let _ = settings.mutate(&keys, |state| {
                    for key in &keys {
                        state.declarations.remove(key);
                    }
                    Ok(())
                });
            }
        });
        Ok(())
    }

    /// The effective value, or `None` for an undeclared key.
    pub fn get(&self, key: &str) -> Option<Value> {
        self.read().resolve(key).map(|(value, _)| value)
    }

    /// Deserializes the effective value into `T`.
    pub fn get_as<T: serde::de::DeserializeOwned>(&self, key: &str) -> Result<T> {
        let value = self
            .get(key)
            .ok_or_else(|| Error::new("settings.unknown-key").with("key", key))?;
        serde_json::from_value(value).map_err(|err| {
            Error::new("settings.type-mismatch")
                .with("key", key)
                .with("reason", err.to_string())
        })
    }

    /// Stores a value in a writable layer; `None` removes it.
    pub fn set(&self, layer: Layer, key: &str, value: Option<Value>) -> Result<()> {
        if layer == Layer::Default {
            return Err(Error::new("settings.layer.read-only").with("layer", "default"));
        }
        let keys = BTreeSet::from([key.to_string()]);
        self.mutate(&keys, |state| {
            let declaration = state
                .declarations
                .get(key)
                .ok_or_else(|| Error::new("settings.unknown-key").with("key", key))?;
            if layer != Layer::Policy
                && state
                    .layers
                    .get(&Layer::Policy)
                    .is_some_and(|policy| policy.contains_key(key))
            {
                return Err(Error::new("settings.locked").with("key", key));
            }
            match value {
                Some(value) => {
                    validate(&declaration.schema, &value).map_err(|cause| {
                        Error::new("settings.rejected")
                            .with("key", key)
                            .caused_by(cause)
                    })?;
                    state
                        .layers
                        .entry(layer)
                        .or_default()
                        .insert(key.to_string(), value);
                }
                None => {
                    if let Some(values) = state.layers.get_mut(&layer) {
                        values.remove(key);
                    }
                }
            }
            Ok(())
        })
    }

    /// Replaces a whole layer (loading `settings.json`). Values are kept even when they do not
    /// validate; [`Settings::inspect`] reports them. Returns the keys with invalid values.
    pub fn load_layer(&self, layer: Layer, values: BTreeMap<String, Value>) -> Result<Vec<String>> {
        if layer == Layer::Default {
            return Err(Error::new("settings.layer.read-only").with("layer", "default"));
        }
        let mut affected: BTreeSet<String> = values.keys().cloned().collect();
        affected.extend(
            self.read()
                .layers
                .get(&layer)
                .into_iter()
                .flat_map(|v| v.keys().cloned()),
        );
        self.mutate(&affected, |state| {
            let invalid = values
                .iter()
                .filter(|(key, value)| {
                    state.declarations.contains_key(*key) && !state.valid(key, value)
                })
                .map(|(key, _)| key.clone())
                .collect();
            state.layers.insert(layer, values);
            Ok(invalid)
        })
    }

    /// The stored values of a layer, for saving.
    pub fn export_layer(&self, layer: Layer) -> BTreeMap<String, Value> {
        self.read().layers.get(&layer).cloned().unwrap_or_default()
    }

    pub fn inspect(&self, key: &str) -> Option<Inspection> {
        let state = self.read();
        let (effective, source) = state.resolve(key)?;
        let layers: BTreeMap<Layer, Value> = WRITABLE
            .iter()
            .filter_map(|layer| {
                state
                    .layers
                    .get(layer)
                    .and_then(|values| values.get(key))
                    .map(|value| (*layer, value.clone()))
            })
            .collect();
        let invalid = layers
            .iter()
            .filter(|(_, value)| !state.valid(key, value))
            .map(|(layer, _)| *layer)
            .collect();
        Some(Inspection {
            key: key.to_string(),
            owner: state.declarations.get(key).map(|decl| decl.owner.clone()),
            effective,
            source,
            locked: layers.contains_key(&Layer::Policy),
            layers,
            invalid,
        })
    }

    pub fn keys(&self) -> Vec<String> {
        self.read().declarations.keys().cloned().collect()
    }
}

#[cfg(test)]
#[path = "settings_test.rs"]
mod tests;
