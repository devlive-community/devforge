//! Key schemes plugins contribute: other default keys for the actions, such as those a user is
//! used to from another editor. The setting `appearance.keymap` holds `default` or a scheme's
//! id (`<plugin id>.<scheme id>`); a scheme that is gone reads as `default`. What the user bound
//! themselves goes before the scheme's keys.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::RwLock;

use devforge_base::{Error, PluginId, Result};
use devforge_core::{KeyOs, KeySequence};
use serde::{Deserialize, Serialize};

/// The extension point.
pub const KEYMAP_POINT: &str = "org.devlive.devforge.platform.keymap";

/// The platform's own keys.
pub const DEFAULT: &str = "default";

/// A scheme as the picker lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SchemeInfo {
    /// `<plugin id>.<scheme id>`.
    pub id: String,
    pub plugin: PluginId,
    /// A text key of the plugin.
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemeDef {
    pub info: SchemeInfo,
    /// The keys of the actions it names; none for one that gets no key.
    pub keys: BTreeMap<String, Vec<KeySequence>>,
}

/// The keys of an action: the same everywhere, or others on macOS.
#[derive(Debug, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum Keys {
    Same(Vec<String>),
    BySystem {
        mac: Vec<String>,
        other: Vec<String>,
    },
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SchemeFile {
    keybindings: BTreeMap<String, Keys>,
}

/// Reads the scheme at `file`: `{"keybindings": {action: ["Ctrl+K Ctrl+C", …]}}`, where an
/// action may also have `{"mac": […], "other": […]}`. `keymap.scheme.invalid` (`path`,
/// `reason`) if it does not read or has a key that is none, on whichever system.
pub fn read(file: &Path, os: KeyOs) -> Result<BTreeMap<String, Vec<KeySequence>>> {
    let invalid = |reason: String| {
        Error::new("keymap.scheme.invalid")
            .with("path", file.display().to_string())
            .with("reason", reason)
    };
    let text = std::fs::read_to_string(file).map_err(|e| invalid(e.to_string()))?;
    let scheme: SchemeFile = serde_json::from_str(&text).map_err(|e| invalid(e.to_string()))?;
    let parse = |keys: &[String], os: KeyOs| {
        keys.iter()
            .map(|key| KeySequence::parse(key, os).map_err(|_| invalid(format!("`{key}`"))))
            .collect::<Result<Vec<_>>>()
    };
    scheme
        .keybindings
        .into_iter()
        .map(|(action, keys)| {
            let (mac, other) = match &keys {
                Keys::Same(keys) => (keys, keys),
                Keys::BySystem { mac, other } => (mac, other),
            };
            let (mac, other) = (parse(mac, KeyOs::Mac)?, parse(other, KeyOs::Other)?);
            Ok((action, if os == KeyOs::Mac { mac } else { other }))
        })
        .collect()
}

/// The schemes of the plugins that are here.
#[derive(Debug, Default)]
pub struct KeySchemes {
    defs: RwLock<Vec<SchemeDef>>,
}

impl KeySchemes {
    /// Adds a scheme, replacing one with the same id.
    pub fn add(&self, def: SchemeDef) {
        let mut defs = self.defs.write().unwrap_or_else(|p| p.into_inner());
        defs.retain(|d| d.info.id != def.info.id);
        defs.push(def);
    }

    pub fn remove_plugin(&self, plugin: &PluginId) {
        let mut defs = self.defs.write().unwrap_or_else(|p| p.into_inner());
        defs.retain(|d| &d.info.plugin != plugin);
    }

    /// Every scheme, sorted by id.
    pub fn list(&self) -> Vec<SchemeInfo> {
        let defs = self.defs.read().unwrap_or_else(|p| p.into_inner());
        let mut found: Vec<SchemeInfo> = defs.iter().map(|d| d.info.clone()).collect();
        found.sort_by(|a, b| a.id.cmp(&b.id));
        found
    }

    /// The keys of scheme `id`, if a plugin contributes it.
    pub fn keys(&self, id: &str) -> Option<BTreeMap<String, Vec<KeySequence>>> {
        let defs = self.defs.read().unwrap_or_else(|p| p.into_inner());
        let found = defs.iter().find(|d| d.info.id == id);
        found.map(|d| d.keys.clone())
    }
}

/// The keys of every action with the scheme `keys` over `defaults`: an action the scheme names
/// has its keys, and another loses those of its own that clash with one of them.
pub fn over(
    mut defaults: BTreeMap<String, Vec<KeySequence>>,
    keys: &BTreeMap<String, Vec<KeySequence>>,
) -> BTreeMap<String, Vec<KeySequence>> {
    // Keys of actions that are not here now (a disabled plugin's) are nobody's.
    let taken: Vec<&KeySequence> = keys
        .iter()
        .filter(|(action, _)| defaults.contains_key(*action))
        .flat_map(|(_, keys)| keys)
        .collect();
    for (action, own) in &mut defaults {
        match keys.get(action) {
            Some(keys) => own.clone_from(keys),
            None => own.retain(|key| {
                !taken
                    .iter()
                    .any(|taken| taken.is_prefix_of(key) || key.is_prefix_of(taken))
            }),
        }
    }
    defaults
}

#[cfg(test)]
#[path = "key_schemes_test.rs"]
mod tests;
