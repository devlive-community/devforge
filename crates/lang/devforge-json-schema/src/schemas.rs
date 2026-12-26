//! Finding and loading the schema of a file.
//!
//! A file's schema is the one it names (`"$schema"`), else the first of the user's mappings
//! (`<plugin>.schemas`) whose `fileMatch` takes it, else, when downloading is on, the first entry of
//! the SchemaStore catalog that does. Local schemas are read at once. Remote ones (and the
//! catalog) are read from the plugin's cache folder when there, else fetched in the background;
//! once one arrives the IDE is told the structure is stale and asks again. A copy older than
//! [`FRESH_FOR`] is used while a new one is fetched. A schema that cannot be had is not asked
//! for again for [`RETRY_AFTER`].

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use serde_json::Value;

use crate::glob::matches_any;
use crate::set::SchemaSet;
use crate::url::{resolve, split_fragment};

/// Where the catalog of public schemas is.
pub const CATALOG_URL: &str = "https://www.schemastore.org/api/json/catalog.json";
/// How long a cached remote schema is used without asking for a new one.
pub const FRESH_FOR: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// How long a schema that could not be loaded is not asked for again.
pub const RETRY_AFTER: Duration = Duration::from_secs(10 * 60);

/// How the plugin reaches the network, and tells the IDE that schemas arrived.
pub trait Remote: Send + Sync {
    /// The text at `url`, or why not.
    fn fetch(&self, url: &str) -> Result<String, String>;
    /// A schema (or the catalog) arrived: the structure the IDE has may be out of date.
    fn changed(&self);
    /// Runs `job` away from the caller.
    fn spawn(&self, job: Box<dyn FnOnce() + Send>) {
        std::thread::spawn(job);
    }
}

/// `fileMatch` patterns and the URL of the schema for the files they take.
pub type Mapping = (Vec<String>, String);

/// What the user set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// `fileMatch` patterns and the schema for the files they take.
    pub mappings: Vec<Mapping>,
    /// Whether remote schemas and the catalog may be downloaded.
    pub download: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            mappings: Vec::new(),
            download: true,
        }
    }
}

impl Settings {
    /// The settings of a plugin whose keys start with `section`: `<section>.schemas` and
    /// `<section>.schemaDownload`.
    pub fn from_values(values: &serde_json::Map<String, Value>, section: &str) -> Self {
        let mappings = values
            .get(&format!("{section}.schemas"))
            .and_then(Value::as_array)
            .map(|entries| entries.iter().filter_map(mapping).collect())
            .unwrap_or_default();
        Self {
            mappings,
            download: values
                .get(&format!("{section}.schemaDownload"))
                .and_then(Value::as_bool)
                .unwrap_or(true),
        }
    }
}

/// A `{fileMatch, url}` entry, of the settings or of the catalog.
fn mapping(entry: &Value) -> Option<Mapping> {
    let patterns = match entry.get("fileMatch")? {
        Value::String(one) => vec![one.clone()],
        Value::Array(many) => many
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect(),
        _ => return None,
    };
    let url = entry.get("url")?.as_str()?.to_string();
    (!patterns.is_empty()).then_some((patterns, url))
}

/// Whether a schema is there to check against.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Ready,
    /// On its way: the IDE hears when it arrives.
    Pending,
    /// It cannot be had (now).
    Unavailable,
}

#[derive(Debug, Default)]
pub struct State {
    pub set: SchemaSet,
    pending: HashSet<String>,
    failed: HashMap<String, Instant>,
    catalog: Option<Arc<Vec<Mapping>>>,
}

/// The schemas known to the plugin, and the way to more.
pub struct Loader {
    remote: Arc<dyn Remote>,
    /// Where remote schemas are kept between runs.
    cache: Option<PathBuf>,
    state: Mutex<State>,
}

/// The URL of the local file at `path`.
pub fn file_url(path: &str) -> String {
    let path = path.replace('\\', "/");
    if path.starts_with('/') {
        format!("file://{path}")
    } else {
        format!("file:///{path}")
    }
}

/// The local path a `file:` URL names.
fn file_path(url: &str) -> Option<PathBuf> {
    let rest = url.strip_prefix("file://")?;
    let rest = rest.replace("%20", " ");
    // `/C:/…` on Windows.
    let rest = match rest.as_bytes() {
        [b'/', drive, b':', ..] if drive.is_ascii_alphabetic() => rest[1..].to_string(),
        _ => rest,
    };
    Some(PathBuf::from(rest))
}

fn is_remote(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

/// A schema's text as a value: JSON, or JSON with comments and trailing commas.
pub fn read_schema(text: &str) -> Option<Value> {
    serde_json::from_str(text)
        .ok()
        .or_else(|| serde_json::from_str(&plain(text)).ok())
}

/// `text` without its comments and trailing commas.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    // Where a comma stands in `out` that nothing but white space followed so far.
    let mut comma = None;
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let length = if rest.starts_with("//") {
            rest.find('\n').unwrap_or(rest.len())
        } else if rest.starts_with("/*") {
            rest.find("*/").map_or(rest.len(), |end| end + 2)
        } else {
            let length = if c == '"' {
                string_length(rest)
            } else {
                c.len_utf8()
            };
            if matches!(c, ']' | '}')
                && let Some(at) = comma
            {
                out.replace_range(at..=at, " ");
            }
            if !c.is_whitespace() {
                comma = (c == ',').then_some(out.len());
            }
            out.push_str(&rest[..length]);
            length
        };
        rest = &rest[length..];
    }
    out
}

/// How long the string `text` starts with is, its quotes included.
fn string_length(text: &str) -> usize {
    let mut escaped = false;
    for (at, c) in text.char_indices().skip(1) {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '"' => return at + 1,
            _ => {}
        }
    }
    text.len()
}

impl std::fmt::Debug for Loader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Loader")
            .field("cache", &self.cache)
            .finish_non_exhaustive()
    }
}

impl Loader {
    pub fn new(remote: Arc<dyn Remote>, cache: Option<PathBuf>) -> Self {
        Self {
            remote,
            cache,
            state: Mutex::default(),
        }
    }

    pub fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// The URL of the schema for the file at `path`, which names `declared` itself (if it
    /// does); `None` when no schema applies or the file is a schema itself.
    pub fn choose(
        self: &Arc<Self>,
        path: &str,
        declared: Option<&str>,
        settings: &Settings,
    ) -> Option<String> {
        let base = file_url(path);
        if let Some(declared) = declared {
            // A schema names its meta-schema: nothing more to check it against here.
            if declared.contains("json-schema.org/") {
                return None;
            }
            return Some(resolve(&base, declared));
        }
        for (patterns, url) in &settings.mappings {
            if matches_any(patterns, path) {
                let url = if Path::new(url).is_absolute() {
                    file_url(url)
                } else {
                    url.clone()
                };
                return Some(resolve(&base, &url));
            }
        }
        if !settings.download {
            return None;
        }
        let catalog = self.catalog()?;
        catalog
            .iter()
            .find(|(patterns, _)| matches_any(patterns, path))
            .map(|(_, url)| url.clone())
    }

    /// The catalog's entries, when it is loaded; asks for it otherwise.
    fn catalog(self: &Arc<Self>) -> Option<Arc<Vec<Mapping>>> {
        if let Some(catalog) = self.state().catalog.clone() {
            return Some(catalog);
        }
        self.ensure(CATALOG_URL, true);
        self.state().catalog.clone()
    }

    /// Makes sure the document at `url` is loaded, or on its way when `download` allows.
    pub fn ensure(self: &Arc<Self>, url: &str, download: bool) -> Status {
        let (document, _) = split_fragment(url);
        let document = document.to_string();
        {
            let state = self.state();
            if state.set.knows(&document) || (document == CATALOG_URL && state.catalog.is_some()) {
                return Status::Ready;
            }
            if state.pending.contains(&document) {
                return Status::Pending;
            }
            if state
                .failed
                .get(&document)
                .is_some_and(|at| at.elapsed() < RETRY_AFTER)
            {
                return Status::Unavailable;
            }
        }
        if let Some(path) = file_path(&document) {
            let value = std::fs::read_to_string(path)
                .ok()
                .and_then(|text| read_schema(&text));
            return self.arrived(&document, value);
        }
        if !is_remote(&document) {
            return self.arrived(&document, None);
        }
        if let Some((value, fresh)) = self.cached(&document) {
            self.arrived(&document, Some(value));
            if !fresh && download {
                self.fetch(document);
            }
            return Status::Ready;
        }
        if !download {
            return Status::Unavailable;
        }
        self.fetch(document.clone());
        // The fetch may be done already.
        let state = self.state();
        if state.set.knows(&document) || (document == CATALOG_URL && state.catalog.is_some()) {
            Status::Ready
        } else if state.pending.contains(&document) {
            Status::Pending
        } else {
            Status::Unavailable
        }
    }

    fn arrived(&self, url: &str, value: Option<Value>) -> Status {
        let mut state = self.state();
        state.pending.remove(url);
        let Some(value) = value else {
            state.failed.insert(url.to_string(), Instant::now());
            return Status::Unavailable;
        };
        state.failed.remove(url);
        if url == CATALOG_URL {
            let entries = value
                .get("schemas")
                .and_then(Value::as_array)
                .map(|schemas| schemas.iter().filter_map(mapping).collect())
                .unwrap_or_default();
            state.catalog = Some(Arc::new(entries));
        } else {
            state.set.insert(url, Arc::new(value));
        }
        Status::Ready
    }

    /// Fetches `url` in the background, keeps it in the cache and tells the IDE.
    fn fetch(self: &Arc<Self>, url: String) {
        if !self.state().pending.insert(url.clone()) {
            return;
        }
        let this = Arc::clone(self);
        self.remote.spawn(Box::new(move || {
            let text = this.remote.fetch(&url).ok();
            let value = text.as_deref().and_then(read_schema);
            if let (Some(text), Some(_)) = (&text, &value) {
                this.keep(&url, text);
            }
            if this.arrived(&url, value) == Status::Ready {
                this.remote.changed();
            }
        }));
    }

    fn cache_file(&self, url: &str) -> Option<PathBuf> {
        let name: String = url
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, '.' | '-') {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        // Long names are cut, with a checksum of the whole so that they stay apart.
        let name = if name.len() > 120 {
            let sum = url.bytes().fold(0u64, |h, b| {
                h.wrapping_mul(1_099_511_628_211) ^ u64::from(b)
            });
            format!("{}-{sum:016x}", &name[..100])
        } else {
            name
        };
        Some(self.cache.as_ref()?.join(format!("{name}.json")))
    }

    /// The cached copy of `url`, and whether it is fresh.
    fn cached(&self, url: &str) -> Option<(Value, bool)> {
        let file = self.cache_file(url)?;
        let text = std::fs::read_to_string(&file).ok()?;
        let value = read_schema(&text)?;
        let age = std::fs::metadata(&file)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|modified| SystemTime::now().duration_since(modified).ok())
            .unwrap_or(Duration::MAX);
        Some((value, age < FRESH_FOR))
    }

    fn keep(&self, url: &str, text: &str) {
        if let Some(file) = self.cache_file(url) {
            if let Some(dir) = file.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(file, text);
        }
    }
}

#[cfg(test)]
#[path = "schemas_test.rs"]
mod tests;
