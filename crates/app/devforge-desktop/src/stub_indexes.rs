//! Indexes a plugin's code computes, contributed to [`STUB_INDEX_POINT`]: the platform builds
//! them with the other indexes of each project, calling the plugin for each file it takes.
//!
//! ```toml
//! [[extensions."org.devlive.devforge.platform.stubIndex"]]
//! id = "java"
//! impl = "stubs"
//! version = 1
//! files = ["*.java"]
//! indexes = ["java.classes", "java.members"]
//! ```
//!
//! The implementation's `index` (`{path, text}`) answers the keys of every index it names at
//! once, each with the offsets where it stands in the file: `{"java.classes": {"Main": [13]}}`.
//! A file is read once for all of them, and what it gave is kept by content like any index's.
//! An index id holds a dot and belongs to one plugin, declared indexes counted; the plugin
//! reads its indexes with `index/get` and `index/keys` (see [`crate::declared_indexes`]). A
//! call that fails gives the file no keys.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use devforge_base::{Error, PluginId, Result};
use devforge_index::{Entries, FileGlobs, FileIndexer, IndexInput, MAX_KEY, offsets_value};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::declared_indexes::{IndexDef, valid_id};
use crate::structure::Caller;

pub const STUB_INDEX_POINT: &str = "org.devlive.devforge.platform.stubIndex";

/// The way to the plugins' code, set once the plugins are up.
pub type CallerCell = Arc<OnceLock<Box<Caller>>>;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StubIndexPayload {
    id: String,
    #[serde(rename = "impl")]
    implementation: String,
    version: u32,
    files: Vec<String>,
    indexes: Vec<String>,
}

/// The indexes `plugin` contributes in `payload`, one for each id it names, all computed by
/// one call per file.
pub fn stub_index_defs(
    plugin: &PluginId,
    payload: &Value,
    caller: CallerCell,
) -> Result<Vec<IndexDef>> {
    let invalid = |reason: String| {
        Error::new("plugin.contribution.invalid")
            .with("plugin", plugin.as_str())
            .with("contribution", STUB_INDEX_POINT)
            .with("reason", reason)
    };
    let parsed: StubIndexPayload =
        serde_json::from_value(payload.clone()).map_err(|e| invalid(e.to_string()))?;
    if parsed.id.trim().is_empty() || parsed.implementation.trim().is_empty() {
        return Err(invalid("id or impl is empty".into()));
    }
    if parsed.files.is_empty() || parsed.files.iter().any(|f| f.trim().is_empty()) {
        return Err(invalid("files are missing or empty".into()));
    }
    if parsed.indexes.is_empty() {
        return Err(invalid("no indexes".into()));
    }
    for id in &parsed.indexes {
        if !valid_id(id) {
            return Err(invalid(format!(
                "index {id:?} is not lowercase letters, digits, '.', '_' and '-' with a dot"
            )));
        }
    }
    let mut declared = parsed.version.to_le_bytes().to_vec();
    declared.extend(serde_json::to_vec(payload).unwrap_or_default());
    let hash = devforge_index::hash(&declared);
    let version = u32::from_le_bytes([hash[0], hash[1], hash[2], hash[3]]);
    let source = Arc::new(StubSource {
        plugin: plugin.clone(),
        implementation: parsed.implementation,
        files: FileGlobs::new(&parsed.files),
        caller,
    });
    Ok(parsed
        .indexes
        .into_iter()
        .map(|id| IndexDef {
            plugin: plugin.clone(),
            indexer: Arc::new(PluginIndexer {
                id,
                version,
                source: Arc::clone(&source),
            }),
        })
        .collect())
}

/// What a plugin's implementation found in one file: the entries of each index it names.
type Found = Arc<HashMap<String, Entries>>;

/// The plugin code that computes some indexes, and what it found last on this thread.
struct StubSource {
    plugin: PluginId,
    implementation: String,
    files: FileGlobs,
    caller: CallerCell,
}

thread_local! {
    /// The source, file and content last computed on this thread: the indexes of one source
    /// are asked about the same file one after the other.
    static LAST: RefCell<Option<(usize, PathBuf, devforge_index::ContentHash, Found)>> =
        const { RefCell::new(None) };
}

impl StubSource {
    fn compute(&self, input: &IndexInput<'_>) -> Found {
        let me = std::ptr::from_ref(self) as usize;
        let hash = devforge_index::hash(input.content);
        let cached = LAST.with(|last| {
            last.borrow()
                .as_ref()
                .filter(|(source, path, content, _)| {
                    *source == me && path == input.path && *content == hash
                })
                .map(|(_, _, _, found)| Arc::clone(found))
        });
        if let Some(found) = cached {
            return found;
        }
        let found = Arc::new(match self.call(input) {
            Ok(found) => found,
            Err(error) => {
                tracing::warn!(plugin = %self.plugin, %error, path = %input.path.display(), "a plugin's index call failed");
                HashMap::new()
            }
        });
        LAST.with(|last| {
            *last.borrow_mut() = Some((me, input.path.to_path_buf(), hash, Arc::clone(&found)));
        });
        found
    }

    fn call(&self, input: &IndexInput<'_>) -> Result<HashMap<String, Entries>> {
        let caller = self
            .caller
            .get()
            .ok_or_else(|| Error::new("index.unavailable"))?;
        let args = json!({
            "path": input.path.display().to_string(),
            "text": String::from_utf8_lossy(input.content),
        });
        let answer = caller(&self.plugin, &self.implementation, "index", &args)?;
        let answer: HashMap<String, BTreeMap<String, Vec<u32>>> = serde_json::from_value(answer)
            .map_err(|e| Error::new("plugin.result.invalid").with("reason", e.to_string()))?;
        Ok(answer
            .into_iter()
            .map(|(index, keys)| {
                let entries = keys
                    .into_iter()
                    .filter(|(key, _)| !key.is_empty() && key.len() <= MAX_KEY)
                    .map(|(key, at)| (key.into_bytes(), offsets_value(at)))
                    .collect();
                (index, entries)
            })
            .collect())
    }
}

/// One index of a [`StubSource`].
struct PluginIndexer {
    id: String,
    version: u32,
    source: Arc<StubSource>,
}

impl FileIndexer for PluginIndexer {
    fn id(&self) -> &str {
        &self.id
    }

    fn version(&self) -> u32 {
        self.version
    }

    fn accepts(&self, path: &Path) -> bool {
        self.source.files.accepts(path)
    }

    /// The plugin may read the path too: a Java file's name names the class it may declare
    /// without saying so.
    fn reads_path(&self) -> bool {
        true
    }

    fn index(&self, input: &IndexInput<'_>) -> Entries {
        self.source
            .compute(input)
            .get(&self.id)
            .cloned()
            .unwrap_or_default()
    }
}

#[cfg(test)]
#[path = "stub_indexes_test.rs"]
mod tests;
