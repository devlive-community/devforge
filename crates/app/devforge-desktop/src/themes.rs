//! Color themes plugins contribute. A theme names the platform theme it builds on (`light` or
//! `dark`) and gives design tokens new colors; tokens it leaves out keep the base's. The page
//! applies the colors over the platform's own tokens (`--df-<token>`), so components, the
//! editor, plugin panels and pages all follow.
//!
//! The setting `appearance.theme` holds `system`, `light`, `dark` or a contributed theme's id
//! (`<plugin id>.<theme id>`); a theme that is gone reads as `system`.
//!
//! The user's own themes, made of files for other editors (`theme_import.rs`), are kept in the
//! `themes` folder next to the settings, as `{"name", "base", "colors"}`; theirs are `own.<file>`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

use devforge_base::{Error, PluginId, Result};
use devforge_protocol::{Endpoint, Router};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::i18n::PLATFORM;
use crate::sessions::{Listeners, from_value, lock, to_value};
use crate::theme_import;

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
    /// A text key of the plugin; empty for one of the user's own.
    pub label: String,
    /// What one of the user's own is called.
    pub name: Option<String>,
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

/// One of the user's own themes as it is kept.
#[derive(Debug, Deserialize)]
struct OwnFile {
    name: String,
    base: Base,
    colors: BTreeMap<String, String>,
}

/// What the ids of the user's own themes start with.
const OWN: &str = "own.";

#[derive(Debug, Deserialize)]
struct PathParams {
    path: PathBuf,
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
    check(&theme.colors).map_err(invalid)?;
    Ok(theme.colors)
}

/// What is wrong with `colors`, if anything.
fn check(colors: &BTreeMap<String, String>) -> std::result::Result<(), String> {
    for (name, value) in colors {
        if !is_token(name) {
            return Err(format!("`{name}` is not a token name"));
        }
        if !is_color(value) {
            return Err(format!("`{value}` of `{name}` is not a color"));
        }
    }
    Ok(())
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

/// A name for the file of a theme called `name`: its letters and digits, joined by `-`.
fn file_name(name: &str) -> String {
    let words: Vec<String> = name
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_ascii_lowercase)
        .collect();
    if words.is_empty() {
        "theme".to_string()
    } else {
        // Never a name Windows keeps for itself, nor one too long.
        let name: String = words.join("-").chars().take(60).collect();
        format!("t-{name}")
    }
}

#[derive(Debug, Default)]
pub struct Themes {
    defs: RwLock<Vec<ThemeDef>>,
    /// Where the user's own themes are kept, once that is known.
    own: Mutex<Option<PathBuf>>,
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

    /// Reads the user's own themes from `folder` and keeps them there from now on. A file that
    /// is none, or has what is no color, is passed over.
    pub fn load_own(&self, folder: PathBuf) {
        for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.extension().is_none_or(|extension| extension != "json") {
                continue;
            }
            let theme = std::fs::read_to_string(&path)
                .map_err(|e| e.to_string())
                .and_then(|text| serde_json::from_str::<OwnFile>(&text).map_err(|e| e.to_string()))
                .and_then(|theme| check(&theme.colors).map(|()| theme));
            match (theme, path.file_stem().and_then(|stem| stem.to_str())) {
                (Ok(theme), Some(stem)) => self.add_own(stem, theme),
                (Err(reason), _) => {
                    tracing::warn!(path = %path.display(), reason, "a theme is not used");
                }
                _ => {}
            }
        }
        *lock(&self.own) = Some(folder);
    }

    fn add_own(&self, stem: &str, theme: OwnFile) {
        let Ok(plugin) = PluginId::parse(PLATFORM) else {
            return;
        };
        self.add(ThemeDef {
            info: ThemeInfo {
                id: format!("{OWN}{stem}"),
                plugin,
                label: String::new(),
                name: Some(theme.name),
                base: theme.base,
            },
            colors: theme.colors,
        });
    }

    /// Makes one of the user's own themes of the file at `path`, instead of one of the same name;
    /// returns its id. See [`theme_import::read`] for what is no theme; `theme.import.unwritable`
    /// (`path`) if it cannot be kept.
    pub fn import(&self, path: &Path) -> Result<String> {
        let theme = theme_import::read(path)?;
        let folder = lock(&self.own)
            .clone()
            .ok_or_else(|| Error::new("theme.import.unwritable").with("path", ""))?;
        let known = self.list();
        let known = known
            .iter()
            .filter_map(|info| Some((info.id.strip_prefix(OWN)?, info.name.as_deref()?)));
        let known: BTreeMap<&str, &str> = known.collect();
        let same = known.iter().find(|(_, name)| **name == theme.name);
        let stem = same.map_or_else(
            || {
                let first = file_name(&theme.name);
                let mut free = std::iter::once(first.clone())
                    .chain((2..).map(|number| format!("{first}-{number}")))
                    .skip_while(|stem| known.contains_key(stem.as_str()));
                free.next().unwrap_or(first)
            },
            |(stem, _)| (*stem).to_string(),
        );
        let file = folder.join(format!("{stem}.json"));
        let unwritable =
            |_| Error::new("theme.import.unwritable").with("path", file.display().to_string());
        std::fs::create_dir_all(&folder).map_err(unwritable)?;
        std::fs::write(&file, format!("{:#}\n", theme_import::kept(&theme))).map_err(unwritable)?;
        self.add_own(
            &stem,
            OwnFile {
                name: theme.name,
                base: theme.base,
                colors: theme.colors,
            },
        );
        Ok(format!("{OWN}{stem}"))
    }

    /// Forgets one of the user's own themes; `theme.unknown` (`theme`) for another.
    pub fn remove(&self, id: &str) -> Result<()> {
        let unknown = || Error::new("theme.unknown").with("theme", id);
        // Only one that is listed: an id is no way to other files.
        let stem = id
            .strip_prefix(OWN)
            .filter(|_| self.list().iter().any(|info| info.id == id))
            .ok_or_else(unknown)?;
        let folder = lock(&self.own).clone().ok_or_else(unknown)?;
        let file = folder.join(format!("{stem}.json"));
        match std::fs::remove_file(&file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(
                    Error::new("theme.import.unwritable").with("path", file.display().to_string())
                );
            }
            _ => {}
        }
        self.defs
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .retain(|d| d.info.id != id);
        self.listeners.notify(CHANGED, Value::Null);
        Ok(())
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
        let this = Arc::clone(self);
        router.request("themes/import", move |params, _context| {
            let params: PathParams = from_value(params)?;
            to_value(&this.import(&params.path)?)
        })?;
        let this = Arc::clone(self);
        router.request("themes/remove", move |params, _context| {
            let params: IdParams = from_value(params)?;
            this.remove(&params.id)?;
            Ok(Value::Null)
        })?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "themes_test.rs"]
mod tests;
