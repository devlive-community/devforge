//! Color themes plugins contribute. A theme names the platform theme it builds on (`light` or
//! `dark`) and gives design tokens new colors; tokens it leaves out keep the base's. The page
//! applies the colors over the platform's own tokens (`--df-<token>`), so components, the
//! editor, plugin panels and pages all follow.
//!
//! The setting `appearance.theme` holds `system`, `light`, `dark` or a contributed theme's id
//! (`<plugin id>.<theme id>`); a theme that is gone reads as `system`.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, RwLock};

use devforge_base::{Error, PluginId, Result};
use devforge_protocol::{Endpoint, Router};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::sessions::{Listeners, from_value, to_value};

/// Sent to every session when themes came or went.
pub const CHANGED: &str = "themes/changed";

/// The platform theme a theme builds on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Base {
    Light,
    Dark,
}

/// A theme as the theme picker lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeInfo {
    /// `<plugin id>.<theme id>`.
    pub id: String,
    pub plugin: PluginId,
    /// A text key of the plugin.
    pub label: String,
    pub base: Base,
}

/// A theme's colors, by token name (`fg-muted` for `--df-fg-muted`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeColors {
    pub base: Base,
    pub colors: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThemeDef {
    pub info: ThemeInfo,
    pub colors: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ThemeFile {
    colors: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize)]
struct IdParams {
    id: String,
}

/// Whether `name` is a token name: lowercase words joined by `-`.
fn is_token(name: &str) -> bool {
    !name.is_empty()
        && name.split('-').all(|word| {
            !word.is_empty()
                && word
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        })
}

/// Whether `value` is a color the page may set: `#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, or
/// `rgb(…)`/`hsl(…)` of numbers and units. Nothing else, so a theme cannot smuggle other CSS in.
pub fn is_color(value: &str) -> bool {
    if let Some(hex) = value.strip_prefix('#') {
        return matches!(hex.len(), 3 | 4 | 6 | 8) && hex.bytes().all(|b| b.is_ascii_hexdigit());
    }
    let inner = ["rgb(", "rgba(", "hsl(", "hsla("]
        .iter()
        .find_map(|start| value.strip_prefix(start))
        .and_then(|rest| rest.strip_suffix(')'));
    inner.is_some_and(|inner| {
        !inner.trim().is_empty()
            && inner
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b" .,%/-".contains(&b))
    })
}

/// Reads the theme file at `file`: `{"colors": {token: color}}`. `theme.invalid` (`path`,
/// `reason`) if it does not read, names something that is not a token or gives a value that
/// is not a color.
pub fn read_colors(file: &Path) -> Result<BTreeMap<String, String>> {
    let invalid = |reason: String| {
        Error::new("theme.invalid")
            .with("path", file.display().to_string())
            .with("reason", reason)
    };
    let text = std::fs::read_to_string(file).map_err(|e| invalid(e.to_string()))?;
    let theme: ThemeFile = serde_json::from_str(&text).map_err(|e| invalid(e.to_string()))?;
    for (name, value) in &theme.colors {
        if !is_token(name) {
            return Err(invalid(format!("`{name}` is not a token name")));
        }
        if !is_color(value) {
            return Err(invalid(format!("`{value}` of `{name}` is not a color")));
        }
    }
    Ok(theme.colors)
}

/// The page background of a theme, when its `bg` is a `#rrggbb` color.
#[cfg_attr(not(feature = "shell"), allow(dead_code))]
pub fn background(colors: &BTreeMap<String, String>) -> Option<(u8, u8, u8)> {
    let hex = colors.get("bg")?.strip_prefix('#')?;
    if hex.len() != 6 {
        return None;
    }
    let channel = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    Some((channel(0)?, channel(2)?, channel(4)?))
}

#[derive(Debug, Default)]
pub struct Themes {
    defs: RwLock<Vec<ThemeDef>>,
    listeners: Listeners,
}

impl Themes {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a theme, replacing one with the same id.
    pub fn add(&self, def: ThemeDef) {
        {
            let mut defs = self.defs.write().unwrap_or_else(|p| p.into_inner());
            defs.retain(|d| d.info.id != def.info.id);
            defs.push(def);
        }
        self.listeners.notify(CHANGED, Value::Null);
    }

    pub fn remove_plugin(&self, plugin: &PluginId) {
        let removed = {
            let mut defs = self.defs.write().unwrap_or_else(|p| p.into_inner());
            let before = defs.len();
            defs.retain(|d| &d.info.plugin != plugin);
            defs.len() != before
        };
        if removed {
            self.listeners.notify(CHANGED, Value::Null);
        }
    }

    /// Every contributed theme, sorted by id.
    pub fn list(&self) -> Vec<ThemeInfo> {
        let mut found: Vec<ThemeInfo> = self
            .defs
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .map(|d| d.info.clone())
            .collect();
        found.sort_by(|a, b| a.id.cmp(&b.id));
        found
    }

    /// The colors of theme `id`; `theme.unknown` (`theme`) if no plugin contributes it.
    pub fn colors(&self, id: &str) -> Result<ThemeColors> {
        self.defs
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .find(|d| d.info.id == id)
            .map(|d| ThemeColors {
                base: d.info.base,
                colors: d.colors.clone(),
            })
            .ok_or_else(|| Error::new("theme.unknown").with("theme", id))
    }

    /// Tells the session behind `endpoint` when themes change.
    pub fn listen(&self, endpoint: Endpoint) {
        self.listeners.listen(endpoint);
    }

    /// Adds the `themes/*` methods to `router`.
    pub fn serve(self: &Arc<Self>, router: &mut Router) -> Result<()> {
        let this = Arc::clone(self);
        router.request("themes/list", move |_params, _context| {
            to_value(&this.list())
        })?;
        let this = Arc::clone(self);
        router.request("themes/get", move |params, _context| {
            let params: IdParams = from_value(params)?;
            to_value(&this.colors(&params.id)?)
        })?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "themes_test.rs"]
mod tests;
