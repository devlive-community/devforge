//! Places in a program's output the console links to: a stack trace's frames, a compiler's
//! errors. A plugin tells how they are written by contributing a pattern to
//! [`CONSOLE_FILTER_POINT`]; no code of it runs:
//!
//! ```toml
//! [[extensions."org.devlive.devforge.platform.consoleFilter"]]
//! id = "sample"
//! pattern = '(?<link>(?<file>[^\s:]+\.sample):(?<line>\d+))'
//! ```
//!
//! The pattern is tried on each line of the output, by the page, so it is written in what this
//! crate's regular expressions and the page's have in common. Its groups say what was found:
//! `file` (required) a path, absolute or in the project, or a file's name; `package` the folders
//! the file is in where only its name is known, separated by dots (`com.example`); `line` and
//! `column` from 1; `link` the text to link, else all that matched. A pattern of what a compiler
//! complains about also has `message`: the page then lists it as a problem, a warning when the
//! group `warning` matched, else an error.
//!
//! The page asks `console/filters` for the patterns and `console/locate` (`{places: [{file,
//! package?}], folder?}`) for the files they mean: a path each, or null for one that is not the
//! project's (a library's frame), which the page then leaves as text. `folder` is where the
//! program ran: a path is looked for from there first. A place marked `near` is a mere name,
//! which is looked for in that folder and the project's own only.

use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, RwLock};

use devforge_base::{Error, PluginId, Result};
use devforge_protocol::Router;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::search::Search;
use crate::sessions::{from_value, to_value};

/// The platform's extension point for places in a program's output.
pub const CONSOLE_FILTER_POINT: &str = "org.devlive.devforge.platform.consoleFilter";
/// The most places `console/locate` looks up at once.
const MOST_PLACES: usize = 1_000;

/// A contributed pattern.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConsoleFilter {
    pub plugin: PluginId,
    /// `<plugin>.<id>`.
    pub id: String,
    pub pattern: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Payload {
    id: String,
    pattern: String,
}

/// A `consoleFilter` extension of `plugin`.
pub fn console_filter(plugin: &PluginId, payload: &Value) -> Result<ConsoleFilter> {
    let invalid = |reason: String| {
        Error::new("plugin.contribution.invalid")
            .with("plugin", plugin.as_str())
            .with("contribution", CONSOLE_FILTER_POINT)
            .with("reason", reason)
    };
    let Payload { id, pattern } =
        serde_json::from_value(payload.clone()).map_err(|e| invalid(e.to_string()))?;
    let regex = regex::Regex::new(&pattern).map_err(|e| invalid(e.to_string()))?;
    if !regex.capture_names().flatten().any(|name| name == "file") {
        return Err(invalid(format!("{id}: the pattern has no group \"file\"")));
    }
    if regex.is_match("") {
        return Err(invalid(format!("{id}: the pattern matches nothing at all")));
    }
    Ok(ConsoleFilter {
        plugin: plugin.clone(),
        id: format!("{plugin}.{id}"),
        pattern,
    })
}

/// A place as a program's output names it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Place {
    file: String,
    #[serde(default)]
    package: Option<String>,
    #[serde(default)]
    near: bool,
}

/// The file `place` means for a program that ran in `folder`.
fn locate_from(folder: &Path, place: &Place) -> Option<PathBuf> {
    let file = place.file.trim();
    if file.is_empty() || place.package.is_some() {
        return None;
    }
    // Without the `.` and `..` in it, so that the file is not opened under two names.
    let mut path = folder.to_path_buf();
    for part in Path::new(file).components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                path.pop();
            }
            Component::Normal(name) => path.push(name),
            Component::Prefix(_) | Component::RootDir => return None,
        }
    }
    path.is_file().then_some(path)
}

/// The file `place` means in the project at `root` with `files` (relative, name).
pub fn locate(root: &Path, files: &[(String, String)], place: &Place) -> Option<PathBuf> {
    let file = place.file.trim();
    // Maven writes `/C:/…` on Windows.
    let file = match file.strip_prefix('/') {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => rest,
        _ => file,
    };
    let given = Path::new(file);
    if given.is_absolute() {
        return given.is_file().then(|| given.to_path_buf());
    }
    let mut wanted = file.replace('\\', "/");
    if let Some(package) = &place.package {
        let folders: Vec<&str> = package.split('.').filter(|part| !part.is_empty()).collect();
        if !folders.is_empty() {
            wanted = format!("{}/{wanted}", folders.join("/"));
        }
    }
    let wanted = wanted.trim_start_matches("./");
    if wanted.is_empty() {
        return None;
    }
    let ending = format!("/{wanted}");
    let mut same = files
        .iter()
        .map(|(relative, _)| relative)
        .filter(|relative| *relative == wanted || relative.ends_with(&ending));
    let first = same.next()?;
    // The one nearest the root, when folders of the project repeat each other.
    let nearest = same.fold(first, |best, other| {
        if other.matches('/').count() < best.matches('/').count() {
            other
        } else {
            best
        }
    });
    Some(root.join(nearest))
}

/// The contributed patterns.
#[derive(Debug, Default)]
pub struct ConsoleFilters {
    filters: RwLock<Vec<ConsoleFilter>>,
}

impl ConsoleFilters {
    pub fn add(&self, filter: ConsoleFilter) {
        let mut filters = self.filters.write().unwrap_or_else(|p| p.into_inner());
        filters.retain(|known| known.id != filter.id);
        filters.push(filter);
    }

    pub fn remove_plugin(&self, plugin: &PluginId) {
        self.filters
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .retain(|filter| &filter.plugin != plugin);
    }

    pub fn list(&self) -> Vec<ConsoleFilter> {
        self.filters
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    /// Adds the `console/*` methods for `window` to `router`.
    pub fn serve(
        self: &Arc<Self>,
        window: &str,
        search: &Arc<Search>,
        router: &mut Router,
    ) -> Result<()> {
        let this = Arc::clone(self);
        router.request("console/filters", move |_params, _context| {
            to_value(&this.list())
        })?;
        let (search, window) = (Arc::clone(search), window.to_string());
        router.request("console/locate", move |params, _context| {
            let LocateParams { mut places, folder } = from_value(params)?;
            places.truncate(MOST_PLACES);
            let project = search.project_files(&window);
            let found: Vec<Option<PathBuf>> = places
                .iter()
                .map(|place| {
                    if let Some(found) = folder.as_ref().and_then(|f| locate_from(f, place)) {
                        return Some(found);
                    }
                    let (root, files) = project.as_ref()?;
                    if place.near {
                        return locate_from(root, place);
                    }
                    locate(root, files, place)
                })
                .collect();
            to_value(&found)
        })?;
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
struct LocateParams {
    places: Vec<Place>,
    #[serde(default)]
    folder: Option<PathBuf>,
}

#[cfg(test)]
#[path = "console_filters_test.rs"]
mod tests;
