//! TextMate grammars plugins contribute, for highlighting files without a language service.
//! The page asks which grammar a file uses and loads the grammar text (and those it includes)
//! by scope name; tokenizing happens in the page.

use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use devforge_base::path::file_name_is;
use devforge_base::{Error, PluginId, Result};
use devforge_protocol::Router;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::sessions::{from_value, to_value};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GrammarDef {
    pub plugin: PluginId,
    pub language: String,
    pub scope_name: String,
    /// The grammar file (JSON).
    pub file: PathBuf,
    /// File name endings, such as `.java`, matched ignoring case.
    pub extensions: Vec<String>,
    /// Whole file names, such as `Dockerfile`, matched ignoring case.
    pub filenames: Vec<String>,
}

/// Which grammar a file uses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GrammarInfo {
    pub language: String,
    pub scope_name: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PathParams {
    path: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ScopeParams {
    scope_name: String,
}

#[derive(Debug, Default)]
pub struct Grammars {
    defs: RwLock<Vec<GrammarDef>>,
}

impl Grammars {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a grammar, replacing one with the same scope name.
    pub fn add(&self, def: GrammarDef) {
        let mut defs = self.defs.write().unwrap_or_else(|p| p.into_inner());
        defs.retain(|d| d.scope_name != def.scope_name);
        defs.push(def);
    }

    pub fn remove_plugin(&self, plugin: &PluginId) {
        self.defs
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .retain(|d| &d.plugin != plugin);
    }

    /// The grammar for the file at `path`: a whole-name match first, then the longest ending.
    pub fn for_path(&self, path: &Path) -> Option<GrammarInfo> {
        let path = &*devforge_base::path::treated(path);
        let name = path.file_name()?.to_string_lossy().to_lowercase();
        let defs = self.defs.read().unwrap_or_else(|p| p.into_inner());
        let info = |d: &GrammarDef| GrammarInfo {
            language: d.language.clone(),
            scope_name: d.scope_name.clone(),
        };
        if let Some(def) = defs
            .iter()
            .find(|d| d.filenames.iter().any(|f| file_name_is(f, &name)))
        {
            return Some(info(def));
        }
        defs.iter()
            .filter_map(|d| {
                d.extensions
                    .iter()
                    .map(|e| e.to_lowercase())
                    .filter(|e| name.ends_with(e.as_str()) && name.len() > e.len())
                    .map(|e| e.len())
                    .max()
                    .map(|len| (len, d))
            })
            .max_by_key(|(len, _)| *len)
            .map(|(_, d)| info(d))
    }

    /// The languages with an ending of their files each has.
    pub fn endings(&self) -> Vec<(String, String)> {
        let defs = self.defs.read().unwrap_or_else(|p| p.into_inner());
        defs.iter()
            .flat_map(|d| {
                d.extensions
                    .iter()
                    .map(|e| (d.language.clone(), e.to_lowercase()))
            })
            .collect()
    }

    /// The text of the grammar `scope_name`.
    pub fn content(&self, scope_name: &str) -> Result<String> {
        let file = self
            .defs
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .find(|d| d.scope_name == scope_name)
            .map(|d| d.file.clone())
            .ok_or_else(|| Error::new("grammar.unknown").with("scope", scope_name))?;
        std::fs::read_to_string(&file).map_err(|e| {
            Error::new("grammar.unreadable")
                .with("scope", scope_name)
                .with("reason", e.to_string())
        })
    }

    /// Adds the `grammars/*` methods to `router`.
    pub fn serve(self: &Arc<Self>, router: &mut Router) -> Result<()> {
        let this = Arc::clone(self);
        router.request("grammars/forPath", move |params, _context| {
            let params: PathParams = from_value(params)?;
            to_value(&this.for_path(Path::new(&params.path)))
        })?;
        let this = Arc::clone(self);
        router.request("grammars/get", move |params, _context| {
            let params: ScopeParams = from_value(params)?;
            let content = this.content(&params.scope_name)?;
            Ok(json!({
                "scopeName": params.scope_name,
                "content": content,
            }))
        })?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "grammars_test.rs"]
mod tests;
