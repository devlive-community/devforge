//! Search everywhere: one query over the files of the window's project, the actions of its
//! menus and the settings, fuzzy matched and ranked in the core.
//!
//! The project's file names are indexed on the first search and kept until its files change:
//! the project is watched while its window is open.
//! A search in one category returns up to the limit from it; a search in all takes the best
//! of each, so a strong file match never hides the action the user meant.

use std::collections::{BTreeMap, HashMap};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use devforge_base::{PluginId, Result};
use devforge_protocol::Router;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::declared_indexes::DeclaredIndexes;
use crate::fuzzy::{Match, fuzzy_match};
use crate::i18n::Translations;
use crate::indexing::Indexing;
use crate::menus::Menus;
use crate::project_watch::{HIDDEN, ProjectWatch};
use crate::projects::Shell;
use crate::sessions::{from_value, lock, to_value};
use crate::settings::SettingsService;
use crate::symbols::{SymbolKind, SymbolSources, line_column};

/// Files a project index holds at most.
const INDEX_LIMIT: usize = 200_000;
/// Results of each category in a search over all of them.
const PER_CATEGORY: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Category {
    Class,
    File,
    Symbol,
    Action,
    Setting,
}

/// One result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hit {
    pub category: Category,
    pub title: String,
    /// Where it is: a folder, a menu, a settings page.
    pub detail: String,
    /// Matched characters of the title (UTF-16 offsets).
    pub positions: Vec<usize>,
    pub score: i64,
    /// What choosing it needs: a path, an action id, a page and key.
    pub data: Value,
    /// False for an action that cannot run now.
    pub enabled: bool,
    pub keybinding: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct QueryParams {
    query: String,
    #[serde(default)]
    category: Option<Category>,
    #[serde(default = "default_limit")]
    limit: usize,
}

/// The most names looked up at once.
const MOST_NAMES: usize = 500;

#[derive(Debug, Deserialize)]
struct NamedParams {
    names: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct FoldersParams {
    query: String,
    #[serde(default = "default_limit")]
    limit: usize,
}

fn default_limit() -> usize {
    50
}

/// Where classes and symbols are found: the projects' indexes, the bundles mounted in them
/// and the names plugins offer.
#[derive(Debug)]
struct Symbols {
    indexing: Arc<Indexing>,
    declared: Arc<DeclaredIndexes>,
    sources: Arc<SymbolSources>,
}

/// Tells pages that files of a watched project changed.
pub const FILES_CHANGED: &str = "search/filesChanged";

/// Called when files of a watched project changed.
type ChangeHook = Box<dyn Fn() + Send + Sync>;

/// A project's files: path relative to the root, and the file name.
pub type Index = Arc<Vec<(String, String)>>;

pub struct Search {
    shell: Arc<dyn Shell>,
    menus: Arc<Menus>,
    settings: Arc<SettingsService>,
    translations: Arc<Translations>,
    indexes: Arc<Mutex<HashMap<PathBuf, Index>>>,
    watch: ProjectWatch,
    /// The projects' indexes and the names plugins offer in them, for classes and symbols.
    symbols: OnceLock<Symbols>,
    on_change: Arc<OnceLock<ChangeHook>>,
}

impl std::fmt::Debug for Search {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Search").finish_non_exhaustive()
    }
}

/// The files under `root`, skipping version control metadata, up to the limit.
pub fn index(root: &Path) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let Ok(listing) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in listing.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if HIDDEN.contains(&name.as_str()) {
                continue;
            }
            let path = entry.path();
            // Links are not followed, so a link to a parent never loops.
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => pending.push(path),
                Ok(kind) if kind.is_file() || kind.is_symlink() => {
                    let relative = path
                        .strip_prefix(root)
                        .unwrap_or(&path)
                        .to_string_lossy()
                        .replace('\\', "/");
                    found.push((relative, name));
                    if found.len() >= INDEX_LIMIT {
                        return found;
                    }
                }
                _ => {}
            }
        }
    }
    found.sort();
    found
}

/// A file's match: on its name, else (weaker) on its path.
fn file_match(query: &str, relative: &str, name: &str) -> Option<Match> {
    if let Some(found) = fuzzy_match(query, name) {
        return Some(found);
    }
    fuzzy_match(query, relative).map(|found| Match {
        score: found.score - 20,
        positions: Vec::new(),
    })
}

fn parent_of(relative: &str) -> String {
    relative
        .rsplit_once('/')
        .map(|(parent, _)| parent.to_string())
        .unwrap_or_default()
}

fn best(mut hits: Vec<Hit>, limit: usize) -> Vec<Hit> {
    hits.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.title.cmp(&b.title)));
    hits.truncate(limit);
    hits
}

impl Search {
    pub fn new(
        shell: Arc<dyn Shell>,
        menus: Arc<Menus>,
        settings: Arc<SettingsService>,
        translations: Arc<Translations>,
    ) -> Self {
        let indexes: Arc<Mutex<HashMap<PathBuf, Index>>> = Arc::default();
        let changed = Arc::clone(&indexes);
        let on_change: Arc<OnceLock<ChangeHook>> = Arc::default();
        let hook = Arc::clone(&on_change);
        Self {
            shell,
            menus,
            settings,
            translations,
            indexes,
            // A change anywhere forgets every index; the next search builds its own again.
            watch: ProjectWatch::new(move |_, _| {
                lock(&changed).clear();
                if let Some(hook) = hook.get() {
                    hook();
                }
            }),
            symbols: OnceLock::new(),
            on_change,
        }
    }

    /// `hook` is called (from a watcher thread) when files of a watched project changed.
    pub fn set_on_change(&self, hook: impl Fn() + Send + Sync + 'static) {
        let _ = self.on_change.set(Box::new(hook));
    }

    /// Where classes and symbols are found.
    pub fn set_symbols(
        &self,
        indexing: Arc<Indexing>,
        declared: Arc<DeclaredIndexes>,
        sources: Arc<SymbolSources>,
    ) {
        let _ = self.symbols.set(Symbols {
            indexing,
            declared,
            sources,
        });
    }

    /// Stops watching the project of a window that closed.
    pub fn window_closed(&self, window: &str) {
        self.watch.window_closed(window);
    }

    fn index_of(&self, root: &Path) -> Index {
        if let Some(found) = lock(&self.indexes).get(root) {
            return Arc::clone(found);
        }
        let built: Index = Arc::new(index(root));
        lock(&self.indexes).insert(root.to_path_buf(), Arc::clone(&built));
        built
    }

    /// The root of the project of `window` and its files (see [`index`]).
    pub fn project_files(&self, window: &str) -> Option<(PathBuf, Index)> {
        let root = self.shell.project_of(window)?;
        self.watch.watch(window, &root);
        let files = self.index_of(&root);
        Some((root, files))
    }

    fn files(&self, window: &str, query: &str, limit: usize) -> Vec<Hit> {
        if query.trim().is_empty() {
            return Vec::new();
        }
        let Some(root) = self.shell.project_of(window) else {
            return Vec::new();
        };
        let index = self.index_of(&root);
        let hits = index
            .iter()
            .filter_map(|(relative, name)| {
                let found = file_match(query, relative, name)?;
                Some(Hit {
                    category: Category::File,
                    title: name.clone(),
                    detail: parent_of(relative),
                    positions: found.positions,
                    score: found.score,
                    data: json!({ "path": root.join(relative).display().to_string() }),
                    enabled: true,
                    keybinding: None,
                })
            })
            .collect();
        best(hits, limit)
    }

    /// The folders holding files of the project of `window` that `query` names, relative to its
    /// root: matches on the name first, all of them (the shortest first) without a query.
    pub fn folders(&self, window: &str, query: &str, limit: usize) -> Vec<String> {
        let Some((_, files)) = self.project_files(window) else {
            return Vec::new();
        };
        let mut all = std::collections::BTreeSet::new();
        for (relative, _) in files.iter() {
            let mut folder = parent_of(relative);
            while !folder.is_empty() && !all.contains(&folder) {
                let above = parent_of(&folder);
                all.insert(folder);
                folder = above;
            }
        }
        let query = query.trim().trim_end_matches('/');
        let mut found: Vec<(i64, String)> = all
            .into_iter()
            .filter_map(|folder| {
                if query.is_empty() {
                    return Some((0, folder));
                }
                let name = folder.rsplit('/').next().unwrap_or_default();
                Some((file_match(query, &folder, name)?.score, folder))
            })
            .collect();
        found.sort_by(|(a, one), (b, other)| {
            b.cmp(a)
                .then_with(|| one.len().cmp(&other.len()))
                .then_with(|| one.cmp(other))
        });
        found.truncate(limit.clamp(1, 200));
        found.into_iter().map(|(_, folder)| folder).collect()
    }

    /// Declarations whose names match: of classes only, or of every symbol.
    fn symbols(&self, window: &str, query: &str, classes_only: bool, limit: usize) -> Vec<Hit> {
        let (Some(symbols), Some(root)) = (self.symbols.get(), self.shell.project_of(window))
        else {
            return Vec::new();
        };
        let mut texts: HashMap<PathBuf, String> = HashMap::new();
        symbols
            .sources
            .find(
                &symbols.indexing,
                &symbols.declared,
                &root,
                query,
                classes_only,
                limit,
            )
            .into_iter()
            .map(|found| {
                let text = texts.entry(found.path.clone()).or_insert_with(|| {
                    std::fs::read(&found.path)
                        .map(|b| String::from_utf8_lossy(&b).into_owned())
                        .unwrap_or_default()
                });
                let (line, from) = line_column(text, found.offset as usize);
                let to = from + found.name.encode_utf16().count();
                let relative = found
                    .path
                    .strip_prefix(&root)
                    .unwrap_or(&found.path)
                    .to_string_lossy()
                    .replace('\\', "/");
                Hit {
                    category: match found.kind {
                        SymbolKind::Class => Category::Class,
                        SymbolKind::Symbol => Category::Symbol,
                    },
                    title: found.name,
                    detail: relative,
                    positions: found.positions,
                    score: found.score,
                    data: json!({
                        "path": found.path.display().to_string(),
                        "line": line,
                        "from": from,
                        "to": to,
                    }),
                    enabled: true,
                    keybinding: None,
                }
            })
            .collect()
    }

    fn actions(&self, window: &str, query: &str, limit: usize) -> Vec<Hit> {
        let hits = self
            .menus
            .searchable_actions(window)
            .into_iter()
            .filter_map(|action| {
                let found = fuzzy_match(query, &action.text)?;
                Some(Hit {
                    category: Category::Action,
                    title: action.text.clone(),
                    detail: action.location,
                    positions: found.positions,
                    score: found.score + if action.enabled { 0 } else { -30 },
                    data: json!({ "id": action.id }),
                    enabled: action.enabled,
                    keybinding: action.keybinding,
                })
            })
            .collect();
        best(hits, limit)
    }

    fn settings(&self, query: &str, limit: usize) -> Vec<Hit> {
        let mut texts: HashMap<PluginId, std::collections::BTreeMap<String, String>> =
            HashMap::new();
        let mut text = |plugin: &PluginId, key: &str| -> String {
            texts
                .entry(plugin.clone())
                .or_insert_with(|| self.translations.messages(plugin))
                .get(key)
                .cloned()
                .unwrap_or_else(|| key.to_string())
        };
        let mut hits = Vec::new();
        for page in self.settings.pages() {
            let Ok(content) = self.settings.page(&page.id) else {
                continue;
            };
            let page_title = text(&page.plugin, &page.title);
            for property in content.properties {
                // A part of the page is opened with it.
                let part = property.schema.get("x-group").and_then(Value::as_str);
                let shown =
                    part.map_or_else(|| page.id.clone(), |part| format!("{}#{part}", page.id));
                let title = property
                    .schema
                    .get("title")
                    .and_then(Value::as_str)
                    .map_or_else(|| property.key.clone(), |key| text(&page.plugin, key));
                let found = fuzzy_match(query, &title).or_else(|| {
                    fuzzy_match(query, &property.key).map(|found| Match {
                        score: found.score - 10,
                        positions: Vec::new(),
                    })
                });
                let Some(found) = found else { continue };
                hits.push(Hit {
                    category: Category::Setting,
                    title,
                    detail: page_title.clone(),
                    positions: found.positions,
                    score: found.score,
                    data: json!({ "page": shown, "key": property.key }),
                    enabled: !property.locked,
                    keybinding: None,
                });
            }
        }
        best(hits, limit)
    }

    /// Results for `query` in `window`, from one category or the best of each.
    pub fn query(
        &self,
        window: &str,
        query: &str,
        category: Option<Category>,
        limit: usize,
    ) -> Vec<Hit> {
        let limit = limit.clamp(1, 200);
        match category {
            Some(Category::Class) => self.symbols(window, query, true, limit),
            Some(Category::File) => self.files(window, query, limit),
            Some(Category::Symbol) => self.symbols(window, query, false, limit),
            Some(Category::Action) => self.actions(window, query, limit),
            Some(Category::Setting) => self.settings(query, limit),
            None => {
                let each = PER_CATEGORY.min(limit);
                let mut hits = self.symbols(window, query, true, each);
                hits.extend(self.actions(window, query, each));
                hits.extend(self.files(window, query, each));
                hits.extend(self.settings(query, each));
                hits
            }
        }
    }

    /// The files of the project of `window` that `names` mean, by name: a path from its root, a
    /// whole path in it, or the end of a path only one file has.
    pub fn named(&self, window: &str, names: &[String]) -> BTreeMap<String, PathBuf> {
        let Some((root, index)) = self.project_files(window) else {
            return BTreeMap::new();
        };
        let find = |name: &str| {
            let written = Path::new(name);
            let inside = written.strip_prefix(&root).unwrap_or(written);
            let plain = |part| matches!(part, Component::Normal(_) | Component::CurDir);
            if name.is_empty() || !inside.components().all(plain) {
                return None;
            }
            let path = root.join(inside);
            if path.is_file() {
                return Some(path);
            }
            let end = inside.to_string_lossy().replace('\\', "/");
            let end = format!("/{}", end.trim_start_matches("./"));
            let mut same = index
                .iter()
                .filter(|(relative, _)| relative.ends_with(&end));
            match (same.next(), same.next()) {
                (Some((relative, _)), None) => Some(root.join(relative)),
                _ => None,
            }
        };
        names
            .iter()
            .take(MOST_NAMES)
            .filter_map(|name| Some((name.clone(), find(name)?)))
            .collect()
    }

    /// Adds the `search/*` methods of the session of `window` to `router`.
    pub fn serve(self: &Arc<Self>, window: &str, router: &mut Router) -> Result<()> {
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("search/query", move |params, context| {
            let params: QueryParams = from_value(params)?;
            if context.token.is_cancelled() {
                return Ok(Value::Null);
            }
            to_value(&this.query(&label, &params.query, params.category, params.limit))
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("search/folders", move |params, _context| {
            let params: FoldersParams = from_value(params)?;
            to_value(&this.folders(&label, &params.query, params.limit))
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("search/named", move |params, _context| {
            let params: NamedParams = from_value(params)?;
            to_value(&this.named(&label, &params.names))
        })?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "search_test.rs"]
mod tests;
