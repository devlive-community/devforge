//! The project's files, one folder level at a time.
//!
//! Folders come before files, each sorted by name ignoring case. Version control metadata is
//! left out. A search keeps the files whose name contains the text and the folders that do or
//! that hold such a file somewhere below; finding those scans the tree within a budget, past
//! which a folder is kept rather than guessed away. [`Options`] change what is shown and how.

use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

use devforge_base::{Error, Result};
use serde_json::{Value, json};

/// One page of a folder: its items and how many there are in all.
#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    pub items: Vec<Value>,
    pub total: usize,
}

/// What files are sorted by, after folders.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortBy {
    #[default]
    Name,
    /// The ending of the name.
    Type,
    /// What changed last comes first.
    Modified,
}

/// How the tree shows the project, as the plugin's settings say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    /// Folders of dependencies and build output too.
    pub excluded: bool,
    /// The size of files and when they changed.
    pub details: bool,
    /// Packages that only hold another package in one row with it.
    pub compact: bool,
    /// The libraries it uses, after its files.
    pub libraries: bool,
    pub sort: SortBy,
    pub folders_first: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            excluded: true,
            details: false,
            compact: true,
            libraries: true,
            sort: SortBy::Name,
            folders_first: true,
        }
    }
}

impl Options {
    /// The options the settings `values` say; the usual ones where they say nothing.
    pub fn read(values: &serde_json::Map<String, Value>) -> Self {
        let usual = Self::default();
        let on = |key: &str, usual: bool| values.get(key).and_then(Value::as_bool).unwrap_or(usual);
        Self {
            excluded: on(SHOW_EXCLUDED, usual.excluded),
            details: on(FILE_DETAILS, usual.details),
            compact: on(COMPACT_PACKAGES, usual.compact),
            libraries: on(SHOW_LIBRARIES, usual.libraries),
            folders_first: on(FOLDERS_FIRST, usual.folders_first),
            sort: match values.get(SORT_BY).and_then(Value::as_str) {
                Some("type") => SortBy::Type,
                Some("modified") => SortBy::Modified,
                _ => SortBy::Name,
            },
        }
    }
}

const SHOW_EXCLUDED: &str = "project-view.showExcluded";
const SHOW_LIBRARIES: &str = "project-view.showLibraries";
const FILE_DETAILS: &str = "project-view.fileDetails";
const COMPACT_PACKAGES: &str = "project-view.compactPackages";
const FOLDERS_FIRST: &str = "project-view.foldersFirst";
const SORT_BY: &str = "project-view.sortBy";

/// Which of some folders are not the project's own: dependencies and build output.
pub type LeftOut<'a> = &'a dyn Fn(&[PathBuf]) -> Vec<PathBuf>;

/// Folders of sources whose folders are packages.
const SOURCE_FOLDERS: [&str; 4] = ["java", "kotlin", "scala", "groovy"];

/// Names never shown.
pub const HIDDEN: &[&str] = &[".git", ".hg", ".svn", ".DS_Store"];

/// Entries a search may look at below one folder before it gives up and keeps the folder.
const SEARCH_BUDGET: usize = 20_000;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    path: PathBuf,
    name: String,
    dir: bool,
}

impl Entry {
    fn extension(&self) -> String {
        if self.dir {
            return String::new();
        }
        let ending = self.name.rsplit_once('.').map(|(_, ending)| ending);
        ending.unwrap_or_default().to_lowercase()
    }

    /// When it changed, in milliseconds since 1970.
    fn modified(&self) -> u64 {
        let changed = fs::metadata(&self.path).and_then(|about| about.modified());
        changed
            .ok()
            .and_then(|at| at.duration_since(UNIX_EPOCH).ok())
            .and_then(|since| u64::try_from(since.as_millis()).ok())
            .unwrap_or(0)
    }
}

/// Puts `found` (by name, folders first) in the order `options` ask for.
fn sort(found: &mut [Entry], options: &Options) {
    let by_name = |a: &Entry, b: &Entry| a.name.to_lowercase().cmp(&b.name.to_lowercase());
    match options.sort {
        SortBy::Name if options.folders_first => return,
        SortBy::Name => found.sort_by(by_name),
        SortBy::Type => found.sort_by_cached_key(Entry::extension),
        SortBy::Modified => found.sort_by_cached_key(|entry| u64::MAX - entry.modified()),
    }
    if options.folders_first {
        found.sort_by_key(|entry| !entry.dir);
    }
}

/// Whether the folder `dir` of the project at `root` holds packages: `src/main/java` and those
/// below it.
fn holds_packages(root: &Path, dir: &Path) -> bool {
    let inside = dir.strip_prefix(root).unwrap_or(Path::new(""));
    let names: Vec<_> = inside
        .components()
        .filter_map(|part| match part {
            Component::Normal(name) => name.to_str(),
            _ => None,
        })
        .collect();
    names
        .windows(3)
        .any(|three| three[0] == "src" && SOURCE_FOLDERS.contains(&three[2]))
}

/// Whether a folder of that name can be a package.
fn is_package(name: &str) -> bool {
    name.chars().all(|c| c.is_alphanumeric() || c == '_')
        && !name.starts_with(|c: char| c.is_ascii_digit())
}

/// The package `entry` with those it only leads to: `com.example.shop`.
fn compacted(mut entry: Entry) -> Entry {
    while entry.dir && is_package(&entry.name.replace('.', "_")) {
        let Ok(inside) = entries(&entry.path) else {
            break;
        };
        let [only] = inside.as_slice() else { break };
        if !only.dir || !is_package(&only.name) {
            break;
        }
        entry = Entry {
            path: only.path.clone(),
            name: format!("{}.{}", entry.name, only.name),
            dir: true,
        };
    }
    entry
}

/// Whether the tree has a row for what is named `name`.
fn shown(name: &str) -> bool {
    !HIDDEN.contains(&name) && !devforge_vfs::half_saved(name)
}

fn entries(dir: &Path) -> Result<Vec<Entry>> {
    let listing = fs::read_dir(dir).map_err(|e| {
        Error::new("files.unreadable")
            .with("path", dir.display().to_string())
            .with("reason", e.to_string())
    })?;
    let mut found: Vec<Entry> = listing
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !shown(&name) {
                return None;
            }
            // Follows links, so a linked folder lists like a folder.
            let dir = entry.path().is_dir();
            Some(Entry {
                path: entry.path(),
                name,
                dir,
            })
        })
        .collect();
    found.sort_by(|a, b| {
        b.dir
            .cmp(&a.dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.name.cmp(&b.name))
    });
    Ok(found)
}

/// Whether a file named like `query` lies below `dir`; `None` if the budget ran out.
fn contains_match(dir: &Path, query: &str, budget: &mut usize) -> Option<bool> {
    let Ok(listing) = entries(dir) else {
        return Some(false);
    };
    for entry in listing {
        if *budget == 0 {
            return None;
        }
        *budget -= 1;
        if entry.name.to_lowercase().contains(query) {
            return Some(true);
        }
        if entry.dir {
            match contains_match(&entry.path, query, budget) {
                Some(false) => {}
                other => return other,
            }
        }
    }
    Some(false)
}

fn item(entry: &Entry, options: &Options) -> Value {
    let has_children = entry.dir
        && fs::read_dir(&entry.path).is_ok_and(|mut listing| {
            listing.any(|e| e.is_ok_and(|e| shown(&e.file_name().to_string_lossy())))
        });
    let path = entry.path.display().to_string();
    let mut item = json!({
        "id": path,
        "name": entry.name,
        "path": path,
        "kind": if entry.dir { "dir" } else { "file" },
        "icon": if entry.dir { "folder" } else { file_icon(&entry.name) },
        "hasChildren": has_children,
        // Files dragged onto a folder move into it.
        "droppable": entry.dir,
    });
    if options.details && !entry.dir {
        item["size"] = json!(fs::metadata(&entry.path).map_or(0, |about| about.len()));
        item["modified"] = json!(entry.modified());
    }
    item
}

/// A built-in icon name for a file.
fn file_icon(name: &str) -> &'static str {
    match name.rsplit('.').next().map(str::to_lowercase).as_deref() {
        Some(
            "java" | "kt" | "rs" | "js" | "ts" | "tsx" | "jsx" | "py" | "go" | "c" | "cpp" | "h",
        ) => "file-code",
        Some("json" | "jsonc") => "file-json",
        Some("xml" | "yml" | "yaml" | "properties" | "toml") => "file-cog",
        Some("md" | "txt") => "file-text",
        Some("png" | "jpg" | "jpeg" | "gif" | "svg" | "webp") => "file-image",
        _ => "file",
    }
}

/// The folder of the project itself, which holds the others; it stays where it is.
pub fn project_item(root: &Path) -> Value {
    let name = root.file_name().map(|name| name.to_string_lossy());
    let place = root.display().to_string();
    let home = std::env::home_dir().filter(|home| home.parent().is_some());
    let below = home.and_then(|home| root.strip_prefix(home).ok().map(Path::to_path_buf));
    let shown = match below {
        Some(below) => format!("~{}{}", std::path::MAIN_SEPARATOR, below.display()),
        None => place.clone(),
    };
    json!({
        "id": place,
        "name": name.unwrap_or_else(|| place.as_str().into()),
        "from": shown,
        "path": place,
        "kind": "dir",
        "icon": "folder",
        "hasChildren": true,
        "droppable": true,
        "open": true,
        "pinned": true,
    })
}

/// One page of the folder `parent` (the project root if `None`) of the project at `root`.
pub fn list(
    root: &Path,
    parent: Option<&str>,
    query: &str,
    offset: usize,
    limit: usize,
    options: &Options,
    left_out: LeftOut<'_>,
) -> Result<Page> {
    let dir = match parent {
        None => root.to_path_buf(),
        Some(parent) => {
            let path = PathBuf::from(parent);
            // Only folders inside the project, however the id is spelled.
            let inside = path
                .canonicalize()
                .ok()
                .zip(root.canonicalize().ok())
                .is_some_and(|(path, root)| path.starts_with(root));
            if !inside || !path.is_dir() {
                return Err(Error::new("view.item.unknown").with("item", parent));
            }
            path
        }
    };
    let query = query.trim().to_lowercase();
    let mut found = entries(&dir)?;
    if !options.excluded {
        let folders: Vec<PathBuf> = found
            .iter()
            .filter(|entry| entry.dir)
            .map(|entry| entry.path.clone())
            .collect();
        let hidden = if folders.is_empty() {
            Vec::new()
        } else {
            left_out(&folders)
        };
        found.retain(|entry| !hidden.contains(&entry.path));
    }
    sort(&mut found, options);
    let compact = options.compact && query.is_empty() && holds_packages(root, &dir);
    let matching: Vec<Entry> = found
        .into_iter()
        .filter(|entry| {
            if query.is_empty() || entry.name.to_lowercase().contains(&query) {
                return true;
            }
            entry.dir
                && contains_match(&entry.path, &query, &mut SEARCH_BUDGET.clone()) != Some(false)
        })
        .collect();
    Ok(Page {
        total: matching.len(),
        items: matching
            .into_iter()
            .skip(offset)
            .take(limit)
            .map(|entry| if compact { compacted(entry) } else { entry })
            .map(|entry| item(&entry, options))
            .collect(),
    })
}

#[cfg(test)]
#[path = "files_test.rs"]
mod tests;
