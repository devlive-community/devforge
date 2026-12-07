//! Search everywhere: one query over the files of the window's project, the actions of its
//! menus and the settings, fuzzy matched and ranked in the core.
//!
//! The project's file names are indexed on the first search and kept until its files change:
//! the project is watched while its window is open.
//! A search in one category returns up to the limit from it; a search in all takes the best
//! of each, so a strong file match never hides the action the user meant.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use devforge_base::{PluginId, Result};
use devforge_protocol::Router;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::fuzzy::{Match, fuzzy_match};
use crate::i18n::Translations;
use crate::menus::Menus;
use crate::project_watch::{HIDDEN, ProjectWatch};
use crate::projects::Shell;
use crate::sessions::{from_value, lock, to_value};
use crate::settings::SettingsService;

/// Files a project index holds at most.
const INDEX_LIMIT: usize = 200_000;
/// Results of each category in a search over all of them.
const PER_CATEGORY: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Category {
    File,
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

fn default_limit() -> usize {
    50
}

/// A project's files: path relative to the root, and the file name.
pub type Index = Arc<Vec<(String, String)>>;

#[derive(Debug)]
pub struct Search {
    shell: Arc<dyn Shell>,
    menus: Arc<Menus>,
    settings: Arc<SettingsService>,
    translations: Arc<Translations>,
    indexes: Arc<Mutex<HashMap<PathBuf, Index>>>,
    watch: ProjectWatch,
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
        Self {
            shell,
            menus,
            settings,
            translations,
            indexes,
            // A change anywhere forgets every index; the next search builds its own again.
            watch: ProjectWatch::new(move || lock(&changed).clear()),
        }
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
                    data: json!({ "page": page.id, "key": property.key }),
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
            Some(Category::File) => self.files(window, query, limit),
            Some(Category::Action) => self.actions(window, query, limit),
            Some(Category::Setting) => self.settings(query, limit),
            None => {
                let each = PER_CATEGORY.min(limit);
                let mut hits = self.actions(window, query, each);
                hits.extend(self.files(window, query, each));
                hits.extend(self.settings(query, each));
                hits
            }
        }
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
        Ok(())
    }
}

#[cfg(test)]
#[path = "search_test.rs"]
mod tests;
