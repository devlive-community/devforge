//! Indexes plugins contribute. Those they declare without code, contributed to
//! [`FILE_INDEX_POINT`], the platform builds natively with the other indexes of each project;
//! those their code computes come from [`crate::stub_indexes`]:
//!
//! ```toml
//! [[extensions."org.devlive.devforge.platform.fileIndex"]]
//! id = "maven.gav"
//! version = 1
//! files = ["pom.xml"]
//! key = { xpath = "/project/(groupId|parent/groupId)" }
//! ```
//!
//! `files` are globs matched against the end of a file's path. `key` (or `keys`, a list) picks
//! the keys: `{ regex = "...", group = 1 }` (a group by number or name), `{ xpath = "..." }`,
//! `{ jsonpath = "..." }` or `{ keyPaths = true }` (see `devforge_index::Extractor`). An id
//! holds a dot, which keeps it apart from the platform's own indexes. The index starts over
//! whenever its declaration changes; it is built alone, and it goes away with its plugin.
//!
//! A plugin reads the indexes it declared, in a project open in a window, with `index/get`
//! (`{root, index, key}` → `{dumb, files: [{path, offsets}]}`) and `index/keys`
//! (`{root, index, prefix, limit}` → `{dumb, keys}`), which take in what the shared index
//! bundles mounted in the project hold (see [`crate::shared_indexes`]).

use std::collections::{BTreeMap, BTreeSet};
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use devforge_base::{Error, PluginId, Result};
use devforge_index::{DeclaredIndexer, Extractor, FileIndexer, SharedIndex, offsets};

use crate::stub_indexes::{CallerCell, stub_index_defs};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::indexing::Indexing;
use crate::sessions::{from_value, lock, to_value};
use crate::shared_indexes::SharedMounts;

pub const FILE_INDEX_POINT: &str = "org.devlive.devforge.platform.fileIndex";
/// Keys `index/keys` gives at most.
const MAX_KEYS: usize = 10_000;

/// An index a plugin contributes.
#[derive(Clone)]
pub struct IndexDef {
    pub plugin: PluginId,
    pub indexer: Arc<dyn FileIndexer>,
}

impl std::fmt::Debug for IndexDef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IndexDef")
            .field("plugin", &self.plugin)
            .field("index", &self.indexer.id())
            .finish()
    }
}

/// Whether `id` may name a plugin's index: lowercase letters, digits, `.`, `_` and `-`, with a
/// dot that keeps it apart from the platform's own indexes.
pub fn valid_id(id: &str) -> bool {
    id.contains('.')
        && !id.starts_with('.')
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct IndexPayload {
    id: String,
    version: u32,
    files: Vec<String>,
    key: Option<ExtractorPayload>,
    #[serde(default)]
    keys: Vec<ExtractorPayload>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ExtractorPayload {
    regex: Option<String>,
    group: Option<Value>,
    xpath: Option<String>,
    jsonpath: Option<String>,
    key_paths: Option<bool>,
}

/// The index `plugin` declares in `payload`.
pub fn index_def(plugin: &PluginId, payload: &Value) -> Result<IndexDef> {
    let invalid = |reason: String| {
        Error::new("plugin.contribution.invalid")
            .with("plugin", plugin.as_str())
            .with("contribution", FILE_INDEX_POINT)
            .with("reason", reason)
    };
    let parsed: IndexPayload =
        serde_json::from_value(payload.clone()).map_err(|e| invalid(e.to_string()))?;
    if !valid_id(&parsed.id) {
        return Err(invalid(format!(
            "id {:?} is not lowercase letters, digits, '.', '_' and '-' with a dot",
            parsed.id
        )));
    }
    if parsed.files.is_empty() || parsed.files.iter().any(|f| f.trim().is_empty()) {
        return Err(invalid("files are missing or empty".into()));
    }
    let mut extractors = Vec::new();
    for extractor in parsed.key.into_iter().chain(parsed.keys) {
        extractors
            .push(extractor_of(extractor).map_err(|e| invalid(e.code().to_string()).caused_by(e))?);
    }
    if extractors.is_empty() {
        return Err(invalid("no key".into()));
    }
    // A change to the declaration starts the index over, as a new version does.
    let version = devforge_index::contribution_version(
        parsed.version,
        &serde_json::to_vec(payload).unwrap_or_default(),
    );
    Ok(IndexDef {
        plugin: plugin.clone(),
        indexer: Arc::new(DeclaredIndexer::new(
            &parsed.id,
            version,
            &parsed.files,
            extractors,
        )),
    })
}

fn extractor_of(payload: ExtractorPayload) -> Result<Extractor> {
    let kinds = usize::from(payload.regex.is_some())
        + usize::from(payload.xpath.is_some())
        + usize::from(payload.jsonpath.is_some())
        + usize::from(payload.key_paths.is_some());
    if kinds != 1 {
        return Err(Error::new("index.extractor-invalid")
            .with("reason", "one of regex, xpath, jsonpath and keyPaths"));
    }
    if payload.group.is_some() && payload.regex.is_none() {
        return Err(Error::new("index.extractor-invalid").with("reason", "group without regex"));
    }
    if let Some(pattern) = payload.regex {
        let group = match payload.group {
            None => None,
            Some(Value::Number(n)) => Some(n.to_string()),
            Some(Value::String(name)) => Some(name),
            Some(_) => {
                return Err(Error::new("index.extractor-invalid")
                    .with("reason", "group is a number or a name"));
            }
        };
        return Extractor::regex(&pattern, group.as_deref());
    }
    if let Some(xpath) = payload.xpath {
        return Extractor::xpath(&xpath);
    }
    if let Some(jsonpath) = payload.jsonpath {
        return Extractor::jsonpath(&jsonpath);
    }
    match payload.key_paths {
        Some(true) => Ok(Extractor::KeyPaths),
        _ => Err(Error::new("index.extractor-invalid").with("reason", "keyPaths is true")),
    }
}

type Listener = Arc<dyn Fn() + Send + Sync>;

/// The indexes plugins contribute; what listens hears when they change.
#[derive(Default)]
pub struct DeclaredIndexes {
    defs: Mutex<Vec<IndexDef>>,
    listeners: Mutex<Vec<Listener>>,
    caller: CallerCell,
    /// Bundles of the indexes plugins compute, mounted in projects.
    shared: Arc<SharedMounts>,
}

impl std::fmt::Debug for DeclaredIndexes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeclaredIndexes")
            .field("defs", &lock(&self.defs).len())
            .finish_non_exhaustive()
    }
}

impl DeclaredIndexes {
    /// How the indexes plugins compute call the plugins' code.
    pub fn set_caller(
        &self,
        caller: impl Fn(&PluginId, &str, &str, &Value) -> Result<Value> + Send + Sync + 'static,
    ) {
        let _ = self.caller.set(Box::new(caller));
    }

    /// Adds `def`, refused when another plugin contributed its id.
    pub fn add(&self, def: IndexDef) -> Result<()> {
        self.add_all(vec![def])
    }

    /// Adds the indexes `plugin` computes, contributed to the stub index point in `payload`.
    pub fn add_stub(&self, plugin: &PluginId, payload: &Value) -> Result<()> {
        self.add_all(stub_index_defs(plugin, payload, self.caller.clone())?)
    }

    /// Adds every def or none: all are refused when another plugin contributed one of the ids.
    fn add_all(&self, new: Vec<IndexDef>) -> Result<()> {
        {
            let mut defs = lock(&self.defs);
            for def in &new {
                let id = def.indexer.id();
                if let Some(taken) = defs
                    .iter()
                    .find(|d| d.indexer.id() == id && d.plugin != def.plugin)
                {
                    return Err(Error::new("index.id-taken")
                        .with("id", id)
                        .with("plugin", taken.plugin.as_str()));
                }
            }
            for def in new {
                let id = def.indexer.id().to_string();
                defs.retain(|d| d.indexer.id() != id);
                defs.push(def);
            }
        }
        self.changed();
        Ok(())
    }

    pub fn remove_plugin(&self, plugin: &PluginId) {
        let removed = {
            let mut defs = lock(&self.defs);
            let before = defs.len();
            defs.retain(|def| def.plugin != *plugin);
            defs.len() != before
        };
        if removed {
            self.changed();
        }
    }

    /// Calls `listener` whenever the indexes change.
    pub fn on_change(&self, listener: impl Fn() + Send + Sync + 'static) {
        lock(&self.listeners).push(Arc::new(listener));
    }

    /// The indexers of the declared indexes.
    pub fn indexers(&self) -> Vec<Arc<dyn FileIndexer>> {
        lock(&self.defs)
            .iter()
            .map(|def| Arc::clone(&def.indexer))
            .collect()
    }

    /// The shared index bundles, mounted in projects.
    pub fn shared(&self) -> &Arc<SharedMounts> {
        &self.shared
    }

    /// The ids and current versions of the indexes `plugin` contributed.
    pub fn versions_of(&self, plugin: &PluginId) -> BTreeMap<String, u32> {
        lock(&self.defs)
            .iter()
            .filter(|def| def.plugin == *plugin)
            .map(|def| (def.indexer.id().to_string(), def.indexer.version()))
            .collect()
    }

    /// The bundles mounted in the project at `root` that hold index `id` at its current
    /// version, with that version.
    pub fn shared_holding(&self, root: &Path, id: &str) -> Vec<(Arc<SharedIndex>, u32)> {
        let Some(version) = lock(&self.defs)
            .iter()
            .find(|def| def.indexer.id() == id)
            .map(|def| def.indexer.version())
        else {
            return Vec::new();
        };
        self.shared
            .mounted(root)
            .into_iter()
            .filter(|bundle| bundle.index(id, version).is_some())
            .map(|bundle| (bundle, version))
            .collect()
    }

    /// Where file `path` of `bundle`, mounted in the project at `root`, is (see
    /// [`SharedMounts::resolve`]).
    pub fn shared_path(&self, root: &Path, bundle: &SharedIndex, path: &str) -> String {
        self.shared.resolve(root, bundle, path)
    }

    fn owner(&self, id: &str) -> Option<PluginId> {
        lock(&self.defs)
            .iter()
            .find(|def| def.indexer.id() == id)
            .map(|def| def.plugin.clone())
    }

    fn changed(&self) {
        let listeners = lock(&self.listeners).clone();
        for listener in listeners {
            listener();
        }
    }

    /// Answers `index/get` and `index/keys` of `plugin`, about an index it declared.
    pub fn plugin_request(
        &self,
        indexing: &Indexing,
        plugin: &PluginId,
        method: &str,
        params: Value,
    ) -> Result<Value> {
        match method {
            "index/get" => {
                let params: GetParams = from_value(params)?;
                self.check_owner(plugin, &params.index)?;
                let found: Option<Result<(bool, Vec<FileHit>)>> =
                    indexing.read(Path::new(&params.root), |index| {
                        let files = index
                            .indexes()
                            .get(&params.index, params.key.as_bytes())?
                            .into_iter()
                            .filter_map(|(file, value)| {
                                Some(FileHit {
                                    path: index.path(file)?.to_path_buf(),
                                    offsets: offsets(&value),
                                })
                            })
                            .collect();
                        Ok((index.is_dumb(), files))
                    });
                let (dumb, mut files) = match found {
                    Some(found) => found?,
                    None => (true, Vec::new()),
                };
                for (bundle, version) in self.shared_holding(Path::new(&params.root), &params.index)
                {
                    files.extend(
                        bundle
                            .get(&params.index, version, params.key.as_bytes())
                            .iter()
                            .filter_map(|(file, value)| {
                                Some(FileHit {
                                    path: PathBuf::from(bundle.path(*file)?),
                                    offsets: offsets(value),
                                })
                            }),
                    );
                }
                to_value(&GetAnswer { dumb, files })
            }
            "index/keys" => {
                let params: KeysParams = from_value(params)?;
                self.check_owner(plugin, &params.index)?;
                let limit = params.limit.unwrap_or(MAX_KEYS).min(MAX_KEYS);
                let found: Option<Result<(bool, Vec<String>)>> =
                    indexing.read(Path::new(&params.root), |index| {
                        let mut keys = Vec::new();
                        index.indexes().scan_prefix(
                            &params.index,
                            params.prefix.as_bytes(),
                            |key, files| {
                                if !files.is_empty() {
                                    keys.push(String::from_utf8_lossy(key).into_owned());
                                }
                                if keys.len() >= limit {
                                    ControlFlow::Break(())
                                } else {
                                    ControlFlow::Continue(())
                                }
                            },
                        )?;
                        Ok((index.is_dumb(), keys))
                    });
                let (dumb, keys) = match found {
                    Some(found) => found?,
                    None => (true, Vec::new()),
                };
                let mut keys: BTreeSet<String> = keys.into_iter().collect();
                for (bundle, version) in self.shared_holding(Path::new(&params.root), &params.index)
                {
                    bundle.scan_prefix(
                        &params.index,
                        version,
                        params.prefix.as_bytes(),
                        |key, _| {
                            keys.insert(String::from_utf8_lossy(key).into_owned());
                            ControlFlow::Continue(())
                        },
                    );
                }
                let keys: Vec<String> = keys.into_iter().take(limit).collect();
                to_value(&KeysAnswer { dumb, keys })
            }
            "index/shared/locate" => {
                let params: LocateParams = from_value(params)?;
                let path = self.shared.location(&params.key)?;
                to_value(&json!({
                    "path": path.display().to_string(),
                    "present": path.is_file(),
                    "versions": self.versions_of(plugin),
                }))
            }
            "index/shared/mount" => {
                let params: MountParams = from_value(params)?;
                let root = Path::new(&params.root);
                let mounted = self.shared.mount(root, &params.key)?;
                if mounted && let Some(base) = &params.base {
                    self.shared.set_base(root, &params.key, Path::new(base));
                }
                to_value(&json!({ "mounted": mounted }))
            }
            _ => Err(Error::new("process.rpc.method-not-found").with("method", method)),
        }
    }

    fn check_owner(&self, plugin: &PluginId, index: &str) -> Result<()> {
        match self.owner(index) {
            Some(owner) if owner == *plugin => Ok(()),
            _ => Err(Error::new("index.not-declared")
                .with("index", index)
                .with("plugin", plugin.as_str())),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct LocateParams {
    key: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct MountParams {
    root: String,
    key: String,
    /// The folder the bundle's file paths are relative to.
    #[serde(default)]
    base: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct GetParams {
    root: String,
    index: String,
    key: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct KeysParams {
    root: String,
    index: String,
    #[serde(default)]
    prefix: String,
    limit: Option<usize>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct FileHit {
    path: PathBuf,
    offsets: Vec<u32>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct GetAnswer {
    /// Whether the indexes are incomplete: more may be found later.
    dumb: bool,
    files: Vec<FileHit>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct KeysAnswer {
    dumb: bool,
    keys: Vec<String>,
}

#[cfg(test)]
#[path = "declared_indexes_test.rs"]
mod tests;
