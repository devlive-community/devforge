//! Several projects in one window. Each is a page of its own: a session with its own label, as
//! if it had a window to itself, so everything that belongs to a project (its SDK, Git, run
//! configurations, terminals, plugins' windows) stays apart without knowing of the others.
//!
//! The project a window was opened for is its *main* one, whose label is the window's. The
//! page of the main project shows the pages of the others in frames over itself, one page at a
//! time. [`Pages`] knows which page belongs to which window and which one is shown; it lives in
//! the shell, which makes and closes windows. The pages ask for:
//!
//! - `windowProjects/list` → `{pages: [{label, project, main}], active}`
//! - `windowProjects/add {path?}`: adds a project, asking for a folder without `path`; one that
//!   is open already is shown where it is
//! - `windowProjects/select {label}`, `windowProjects/remove {label}`
//!
//! and hear [`CHANGED`] whenever the answer of the first is another one.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use devforge_base::{Error, Result};
use devforge_protocol::Router;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::projects::{ProjectInfo, Projects};
use crate::sessions::{from_value, to_value};

/// Sent to the pages of a window whose projects, or the one shown, changed.
pub const CHANGED: &str = "windowProjects/changed";

/// A project in a window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub label: String,
    pub project: ProjectInfo,
    /// Whether the window was opened for it.
    pub main: bool,
}

/// The projects in a window, and the label of the one shown.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    pub pages: Vec<Page>,
    pub active: String,
}

type Hook = Box<dyn Fn(&Group) + Send + Sync>;

/// Which projects each window shows, by the window's label.
#[derive(Default)]
pub struct Pages {
    groups: Mutex<BTreeMap<String, Group>>,
    hooks: Mutex<Vec<Hook>>,
}

impl std::fmt::Debug for Pages {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pages")
            .field("groups", &*self.lock())
            .finish_non_exhaustive()
    }
}

impl Pages {
    fn lock(&self) -> MutexGuard<'_, BTreeMap<String, Group>> {
        self.groups.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Calls `hook` with a window's projects after they changed.
    pub fn on_change(&self, hook: impl Fn(&Group) + Send + Sync + 'static) {
        let mut hooks = self.hooks.lock().unwrap_or_else(|p| p.into_inner());
        hooks.push(Box::new(hook));
    }

    fn changed(&self, group: &Group) {
        for hook in self.hooks.lock().unwrap_or_else(|p| p.into_inner()).iter() {
            hook(group);
        }
    }

    /// The window `label` was opened for `project`.
    pub fn opened(&self, label: &str, project: ProjectInfo) {
        let page = Page {
            label: label.to_string(),
            project,
            main: true,
        };
        let group = Group {
            pages: vec![page],
            active: label.to_string(),
        };
        self.lock().insert(label.to_string(), group);
    }

    /// The window `window` is gone; the labels of the projects that were in it besides its own.
    pub fn closed(&self, window: &str) -> Vec<String> {
        let group = self.lock().remove(window).unwrap_or_default();
        let others = group.pages.into_iter().filter(|page| !page.main);
        others.map(|page| page.label).collect()
    }

    /// The window the page `label` is in.
    pub fn window_of(&self, label: &str) -> Option<String> {
        let groups = self.lock();
        let mut found = groups
            .iter()
            .filter(|(_, group)| group.pages.iter().any(|page| page.label == label));
        found.next().map(|(window, _)| window.clone())
    }

    /// The projects in the window that has the page `label`.
    pub fn group_of(&self, label: &str) -> Option<Group> {
        let window = self.window_of(label)?;
        self.lock().get(&window).cloned()
    }

    /// Puts `project` as the page `label` into the window of the page `beside`, and shows it.
    pub fn add(&self, beside: &str, label: &str, project: ProjectInfo) -> Result<()> {
        let unknown = || Error::new("window.projects-unavailable");
        let window = self.window_of(beside).ok_or_else(unknown)?;
        let group = {
            let mut groups = self.lock();
            let group = groups.get_mut(&window).ok_or_else(unknown)?;
            group.pages.push(Page {
                label: label.to_string(),
                project,
                main: false,
            });
            group.active = label.to_string();
            group.clone()
        };
        self.changed(&group);
        Ok(())
    }

    /// Shows the page `label` in its window; `false` when no window has it.
    pub fn select(&self, label: &str) -> bool {
        let Some(window) = self.window_of(label) else {
            return false;
        };
        let group = {
            let mut groups = self.lock();
            let Some(group) = groups.get_mut(&window).filter(|g| g.active != label) else {
                return true;
            };
            group.active = label.to_string();
            group.clone()
        };
        self.changed(&group);
        true
    }

    /// Takes the page `label` out of its window, which then shows the one before it; `false`
    /// when it is a window's main one, or in none.
    pub fn remove(&self, label: &str) -> bool {
        let Some(window) = self.window_of(label).filter(|window| window != label) else {
            return false;
        };
        let group = {
            let mut groups = self.lock();
            let Some(group) = groups.get_mut(&window) else {
                return false;
            };
            let Some(at) = group.pages.iter().position(|page| page.label == label) else {
                return false;
            };
            group.pages.remove(at);
            if group.active == label {
                group.active = group.pages[at.saturating_sub(1)].label.clone();
            }
            group.clone()
        };
        self.changed(&group);
        true
    }

    /// The paths of the projects in each window, the main one first.
    pub fn paths(&self) -> Vec<Vec<String>> {
        let mut groups: Vec<Group> = self.lock().values().cloned().collect();
        // In the order the windows opened: `project-10` is after `project-9`.
        groups.sort_by_key(|g| {
            let label = g.pages.first().map(|p| p.label.clone()).unwrap_or_default();
            (label.len(), label)
        });
        let paths = |g: Group| g.pages.into_iter().map(|p| p.project.path).collect();
        groups.into_iter().map(paths).collect()
    }
}

/// Adds the project at `path` to the window of the page `beside`; one that is open already is
/// shown where it is.
pub fn add(projects: &Projects, beside: &str, path: &Path) -> Result<ProjectInfo> {
    let project = Projects::check(path)?;
    projects.shell().add_page(beside, &project)?;
    projects.opened(Path::new(&project.path))?;
    Ok(project)
}

/// Asks for a folder and adds it like [`add`]; `None` when the user cancels.
pub fn pick_and_add(projects: &Projects, beside: &str) -> Result<Option<ProjectInfo>> {
    match projects.shell().pick_folder() {
        Some(path) => add(projects, beside, &path).map(Some),
        None => Ok(None),
    }
}

/// Adds the `windowProjects/*` methods of the page `label` to `router`.
pub fn serve(projects: &Arc<Projects>, label: &str, router: &mut Router) -> Result<()> {
    #[derive(Deserialize)]
    struct Labelled {
        label: String,
    }
    /// The pages, and whether `other` is one of those in the window of `label`.
    fn beside(projects: &Projects, label: &str, other: &str) -> Result<Arc<Pages>> {
        let pages = projects.shell().pages();
        pages
            .filter(|pages| {
                let window = pages.window_of(label);
                window.is_some() && window == pages.window_of(other)
            })
            .ok_or_else(|| Error::new("window.projects-unavailable"))
    }
    let (this, own) = (Arc::clone(projects), label.to_string());
    router.request("windowProjects/list", move |_params, _context| {
        let pages = this.shell().pages();
        to_value(&pages.and_then(|p| p.group_of(&own)).unwrap_or_default())
    })?;
    let (this, own) = (Arc::clone(projects), label.to_string());
    router.request("windowProjects/add", move |params, _context| {
        #[derive(Default, Deserialize)]
        #[serde(default)]
        struct Args {
            path: Option<PathBuf>,
        }
        let args: Args = if params.is_null() {
            Args::default()
        } else {
            from_value(params)?
        };
        let project = match args.path {
            Some(path) => Some(add(&this, &own, &path)?),
            None => pick_and_add(&this, &own)?,
        };
        Ok(json!({ "project": project }))
    })?;
    let (this, own) = (Arc::clone(projects), label.to_string());
    router.request("windowProjects/select", move |params, _context| {
        let Labelled { label } = from_value(params)?;
        beside(&this, &own, &label)?.select(&label);
        Ok(Value::Null)
    })?;
    let (this, own) = (Arc::clone(projects), label.to_string());
    router.request("windowProjects/remove", move |params, _context| {
        let Labelled { label } = from_value(params)?;
        beside(&this, &own, &label)?;
        this.shell().close_window(&label)?;
        Ok(Value::Null)
    })?;
    Ok(())
}

#[cfg(test)]
#[path = "window_projects_test.rs"]
mod tests;
