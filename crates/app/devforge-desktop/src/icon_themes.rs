//! Icons for files, folders and the symbols of code that plugins contribute, as a set the user chooses: the setting
//! `appearance.icons` holds `auto` (the first set there is, else the platform's own icons),
//! `none` (the platform's own) or a set's id (`<plugin id>.<set id>`).
//!
//! A set is a JSON file:
//!
//! ```json
//! {
//!   "icons": "icons",
//!   "file": "file", "folder": "folder", "folderOpen": "folder-open",
//!   "names": { "pom.xml": "maven" },
//!   "extensions": { "java": "java", "d.ts": "typescript" },
//!   "folders": { "src": "folder-src" },
//!   "symbols": { "class": "symbol-class", "method": "symbol-method" }
//! }
//! ```
//!
//! `icons` is a folder of SVG files next to it; everything else names one of them without
//! `.svg`. A file is looked up by its whole name, then by its longest ending, then `file`. An
//! open folder shows `<icon>-open` where the set has it. `symbols` are the icons of what code is
//! made of, by kind; one that is not named keeps the platform's own. Pages draw them as pictures, in which
//! no script runs and nothing is loaded.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{Arc, RwLock};

use devforge_base::{Error, PluginId, Result};
use devforge_protocol::{Endpoint, Router};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::sessions::{Listeners, from_value, to_value};

/// Sent to every session when icon sets came or went.
pub const CHANGED: &str = "iconThemes/changed";
/// The largest icon, in bytes.
const MOST: u64 = 32 << 10;

/// A set as the picker lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IconThemeInfo {
    /// `<plugin id>.<set id>`.
    pub id: String,
    pub plugin: PluginId,
    /// A text key of the plugin.
    pub label: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct IconFile {
    icons: String,
    file: String,
    folder: String,
    #[serde(default)]
    folder_open: Option<String>,
    #[serde(default)]
    names: BTreeMap<String, String>,
    #[serde(default)]
    extensions: BTreeMap<String, String>,
    #[serde(default)]
    folders: BTreeMap<String, String>,
    #[serde(default)]
    symbols: BTreeMap<String, String>,
}

/// A set with its pictures, by name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Icons {
    pub file: String,
    pub folder: String,
    pub folder_open: Option<String>,
    /// By name, in lower case.
    pub names: BTreeMap<String, String>,
    pub extensions: BTreeMap<String, String>,
    pub folders: BTreeMap<String, String>,
    /// By the kind of symbol, such as `class` or `typeParameter`.
    pub symbols: BTreeMap<String, String>,
    /// The SVG of each icon.
    pub pictures: BTreeMap<String, String>,
}

#[derive(Debug, Clone)]
pub struct IconThemeDef {
    pub info: IconThemeInfo,
    pub icons: Icons,
}

fn is_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Reads the set at `file`. `icon-theme.invalid` (`path`, `reason`) if it does not read, or
/// names an icon that is not there or is no SVG.
pub fn read(file: &Path) -> Result<Icons> {
    let invalid = |reason: String| {
        Error::new("icon-theme.invalid")
            .with("path", file.display().to_string())
            .with("reason", reason)
    };
    let text = std::fs::read_to_string(file).map_err(|e| invalid(e.to_string()))?;
    let set: IconFile = serde_json::from_str(&text).map_err(|e| invalid(e.to_string()))?;
    if !is_name(&set.icons) {
        return Err(invalid(format!("`{}` is not a folder's name", set.icons)));
    }
    let folder = file.with_file_name(&set.icons);
    let mut wanted: BTreeSet<&String> = [&set.file, &set.folder].into();
    wanted.extend(&set.folder_open);
    for icons in [&set.names, &set.extensions, &set.folders, &set.symbols] {
        wanted.extend(icons.values());
    }
    let mut pictures = BTreeMap::new();
    for name in wanted {
        if !is_name(name) {
            return Err(invalid(format!("`{name}` is not an icon's name")));
        }
        pictures.insert(name.clone(), picture(&folder, name).map_err(invalid)?);
        // The open one goes without saying.
        let open = format!("{name}-open");
        if set.folders.values().any(|folder| folder == name)
            && folder.join(format!("{open}.svg")).is_file()
        {
            let drawn = picture(&folder, &open).map_err(invalid)?;
            pictures.insert(open, drawn);
        }
    }
    let lower = |icons: BTreeMap<String, String>| {
        let icons = icons.into_iter();
        icons
            .map(|(key, icon)| (key.to_lowercase(), icon))
            .collect()
    };
    Ok(Icons {
        file: set.file,
        folder: set.folder,
        folder_open: set.folder_open,
        names: lower(set.names),
        extensions: lower(set.extensions),
        folders: lower(set.folders),
        symbols: set.symbols,
        pictures,
    })
}

/// The SVG called `name` in `folder`, or what is wrong with it.
fn picture(folder: &Path, name: &str) -> std::result::Result<String, String> {
    let file = folder.join(format!("{name}.svg"));
    let wrong = |reason: String| format!("{name}.svg: {reason}");
    let size = std::fs::metadata(&file).map_err(|e| wrong(e.to_string()))?;
    if size.len() > MOST {
        return Err(wrong(format!("larger than {MOST} bytes")));
    }
    let text = std::fs::read_to_string(&file).map_err(|e| wrong(e.to_string()))?;
    let text = text.trim();
    if text.starts_with("<svg") && text.ends_with("</svg>") {
        Ok(text.to_string())
    } else {
        Err(wrong("not an SVG picture".to_string()))
    }
}

#[derive(Debug, Deserialize)]
struct IdParams {
    id: String,
}

#[derive(Debug, Default)]
pub struct IconThemes {
    defs: RwLock<Vec<IconThemeDef>>,
    listeners: Listeners,
}

impl IconThemes {
    /// Adds a set, replacing one with the same id.
    pub fn add(&self, def: IconThemeDef) {
        {
            let mut defs = self.defs.write().unwrap_or_else(|p| p.into_inner());
            defs.retain(|d| d.info.id != def.info.id);
            defs.push(def);
            defs.sort_by(|a, b| a.info.id.cmp(&b.info.id));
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

    /// Every set, sorted by id.
    pub fn list(&self) -> Vec<IconThemeInfo> {
        let defs = self.defs.read().unwrap_or_else(|p| p.into_inner());
        defs.iter().map(|d| d.info.clone()).collect()
    }

    /// The icons of the set `id`; `icon-theme.unknown` (`theme`) if no plugin contributes it.
    pub fn icons(&self, id: &str) -> Result<Icons> {
        let defs = self.defs.read().unwrap_or_else(|p| p.into_inner());
        defs.iter()
            .find(|d| d.info.id == id)
            .map(|d| d.icons.clone())
            .ok_or_else(|| Error::new("icon-theme.unknown").with("theme", id))
    }

    /// Tells the session behind `endpoint` when sets change.
    pub fn listen(&self, endpoint: Endpoint) {
        self.listeners.listen(endpoint);
    }

    /// Adds the `iconThemes/*` methods to `router`.
    pub fn serve(self: &Arc<Self>, router: &mut Router) -> Result<()> {
        let this = Arc::clone(self);
        router.request("iconThemes/list", move |_params, _context| {
            to_value(&this.list())
        })?;
        let this = Arc::clone(self);
        router.request("iconThemes/get", move |params, _context| {
            let params: IdParams = from_value(params)?;
            to_value(&this.icons(&params.id)?)
        })?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "icon_themes_test.rs"]
mod tests;
