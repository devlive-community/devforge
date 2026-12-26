//! What goto class and goto symbol search: names in plugins' indexes. A plugin contributes to
//! [`GOTO_SYMBOL_POINT`] an index of its own whose keys are names and whose values are where
//! they are declared (offsets, as the stub and declared indexes keep them), and whether they
//! name classes or other symbols:
//!
//! ```toml
//! [[extensions."org.devlive.devforge.platform.gotoSymbol"]]
//! index = "java.classes"
//! kind = "class"
//! ```
//!
//! Goto class searches the indexes of classes; goto symbol searches them all, in the
//! project's own indexes and in the shared index bundles mounted in it.

use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use devforge_base::{Error, PluginId, Result};
use devforge_index::offsets;
use serde::Deserialize;
use serde_json::Value;

use crate::declared_indexes::{DeclaredIndexes, valid_id};
use crate::fuzzy::Query;
use crate::indexing::Indexing;
use crate::sessions::lock;

pub const GOTO_SYMBOL_POINT: &str = "org.devlive.devforge.platform.gotoSymbol";
/// Matches one index gives at most before the best are picked.
const MAX_MATCHES: usize = 20_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SymbolKind {
    Class,
    Symbol,
}

/// An index of names a plugin offers to goto.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SymbolSource {
    pub plugin: PluginId,
    pub index: String,
    pub kind: SymbolKind,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SourcePayload {
    index: String,
    kind: SymbolKind,
}

/// The source `plugin` contributes in `payload`.
pub fn symbol_source(plugin: &PluginId, payload: &Value) -> Result<SymbolSource> {
    let invalid = |reason: String| {
        Error::new("plugin.contribution.invalid")
            .with("plugin", plugin.as_str())
            .with("contribution", GOTO_SYMBOL_POINT)
            .with("reason", reason)
    };
    let parsed: SourcePayload =
        serde_json::from_value(payload.clone()).map_err(|e| invalid(e.to_string()))?;
    if !valid_id(&parsed.index) {
        return Err(invalid(format!(
            "index {:?} is not a plugin's index",
            parsed.index
        )));
    }
    Ok(SymbolSource {
        plugin: plugin.clone(),
        index: parsed.index,
        kind: parsed.kind,
    })
}

/// The indexes plugins offer to goto.
#[derive(Debug, Default)]
pub struct SymbolSources {
    sources: Mutex<Vec<SymbolSource>>,
}

/// A declaration whose name matched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub name: String,
    pub kind: SymbolKind,
    pub path: PathBuf,
    /// Where the name stands in the file, in bytes.
    pub offset: u32,
    pub score: i64,
    /// Matched characters of the name (UTF-16 offsets).
    pub positions: Vec<usize>,
}

impl SymbolSources {
    pub fn add(&self, source: SymbolSource) {
        let mut sources = lock(&self.sources);
        if !sources.contains(&source) {
            sources.push(source);
        }
    }

    pub fn remove_plugin(&self, plugin: &PluginId) {
        lock(&self.sources).retain(|s| s.plugin != *plugin);
    }

    /// The best `limit` declarations in the project at `root` whose names match `query`: of
    /// classes only, or of every source.
    pub fn find(
        &self,
        indexing: &Indexing,
        declared: &DeclaredIndexes,
        root: &Path,
        query: &str,
        classes_only: bool,
        limit: usize,
    ) -> Vec<Found> {
        if query.trim().is_empty() {
            return Vec::new();
        }
        let sources: Vec<SymbolSource> = lock(&self.sources)
            .iter()
            .filter(|s| !classes_only || s.kind == SymbolKind::Class)
            .cloned()
            .collect();
        let query = &Query::new(query);
        let mut found = Vec::new();
        for source in sources {
            let read = indexing.read(root, |index| {
                let mut matched = Vec::new();
                let scanned = index
                    .indexes()
                    .scan_prefix(&source.index, b"", |key, files| {
                        let name = String::from_utf8_lossy(key);
                        if let Some(hit) = query.find(&name) {
                            for (file, value) in files {
                                let Some(path) = index.path(file) else {
                                    continue;
                                };
                                let at = offsets(&value);
                                for offset in if at.is_empty() { vec![0] } else { at } {
                                    matched.push(Found {
                                        name: name.to_string(),
                                        kind: source.kind,
                                        path: path.to_path_buf(),
                                        offset,
                                        score: hit.score,
                                        positions: hit.positions.clone(),
                                    });
                                }
                            }
                        }
                        if matched.len() >= MAX_MATCHES {
                            ControlFlow::Break(())
                        } else {
                            ControlFlow::Continue(())
                        }
                    });
                // An index not built (yet) offers nothing.
                scanned.map(|()| matched).unwrap_or_default()
            });
            found.extend(read.unwrap_or_default());
            for (bundle, version) in declared.shared_holding(root, &source.index) {
                let mut matched = 0;
                bundle.scan_prefix(&source.index, version, b"", |key, files| {
                    let name = String::from_utf8_lossy(key);
                    if let Some(hit) = query.find(&name) {
                        for (file, value) in files {
                            let Some(path) = bundle.path(*file) else {
                                continue;
                            };
                            let at = offsets(value);
                            for offset in if at.is_empty() { vec![0] } else { at } {
                                matched += 1;
                                found.push(Found {
                                    name: name.to_string(),
                                    kind: source.kind,
                                    path: PathBuf::from(declared.shared_path(root, &bundle, path)),
                                    offset,
                                    score: hit.score,
                                    positions: hit.positions.clone(),
                                });
                            }
                        }
                    }
                    if matched >= MAX_MATCHES {
                        ControlFlow::Break(())
                    } else {
                        ControlFlow::Continue(())
                    }
                });
            }
        }
        found.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then_with(|| a.name.len().cmp(&b.name.len()))
                .then_with(|| a.name.cmp(&b.name))
                .then_with(|| a.path.cmp(&b.path))
                .then_with(|| a.offset.cmp(&b.offset))
        });
        found.truncate(limit);
        found
    }
}

/// The line (from 0) and UTF-16 column of byte `offset` in `text`.
pub fn line_column(text: &str, offset: usize) -> (usize, usize) {
    let mut offset = offset.min(text.len());
    while !text.is_char_boundary(offset) {
        offset -= 1;
    }
    let before = &text[..offset];
    let line_start = before.rfind('\n').map_or(0, |i| i + 1);
    let line = before.matches('\n').count();
    (line, text[line_start..offset].encode_utf16().count())
}

#[cfg(test)]
#[path = "symbols_test.rs"]
mod tests;
