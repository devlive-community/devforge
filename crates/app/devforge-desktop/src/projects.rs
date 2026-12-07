//! Opening projects. A project is a directory; each open project has its own window. Whatever
//! needs the windowing system (the folder picker, windows) goes through [`Shell`], so the
//! rules here run without one.

use std::fmt::Debug;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use devforge_base::{Error, Result};
use devforge_protocol::{Endpoint, Router};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::recent::{RecentProjects, project_name};
use crate::sessions::{Listeners, from_value, to_value};

/// Sent to every session when the recent projects change.
pub const RECENT_CHANGED: &str = "recentProjects/changed";

/// A project about to be shown in a window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectInfo {
    pub path: String,
    pub name: String,
}

/// What the windowing system does for projects.
pub trait Shell: Send + Sync + Debug {
    /// Asks the user for a directory; `None` if they cancel.
    fn pick_folder(&self) -> Option<PathBuf>;
    /// Asks the user for a file, starting in `directory`; `None` if they cancel.
    fn pick_file(&self, directory: Option<&Path>) -> Option<PathBuf>;
    /// Shows `project` in its window, creating the window or focusing the one it has.
    fn show_project(&self, project: &ProjectInfo) -> Result<()>;
    /// The directory of the project shown in `window`, if it shows one.
    fn project_of(&self, window: &str) -> Option<PathBuf>;
    /// Closes the window labelled `window`.
    fn close_window(&self, window: &str) -> Result<()>;
    /// Ends the application.
    fn quit(&self);
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PathParams {
    path: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct ListParams {
    query: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PinParams {
    path: String,
    pinned: bool,
}

#[derive(Debug)]
pub struct Projects {
    recent: RecentProjects,
    shell: Arc<dyn Shell>,
    listeners: Listeners,
}

impl Projects {
    pub fn new(recent: RecentProjects, shell: Arc<dyn Shell>) -> Self {
        Self {
            recent,
            shell,
            listeners: Listeners::default(),
        }
    }

    pub fn shell(&self) -> &Arc<dyn Shell> {
        &self.shell
    }

    pub fn recent(&self) -> &RecentProjects {
        &self.recent
    }

    /// Opens the directory at `path` and puts it at the top of the recent projects.
    pub fn open(&self, path: &Path) -> Result<ProjectInfo> {
        let missing = || Error::new("project.not-found").with("path", path.display().to_string());
        let path = path.canonicalize().map_err(|_| missing())?;
        if !path.is_dir() {
            return Err(
                Error::new("project.not-a-directory").with("path", path.display().to_string())
            );
        }
        let project = ProjectInfo {
            path: path.display().to_string(),
            name: project_name(&path),
        };
        self.shell.show_project(&project)?;
        self.recent.opened(&path)?;
        self.changed();
        Ok(project)
    }

    /// Lets the user pick a directory and opens it; `None` if they cancel.
    pub fn pick_and_open(&self) -> Result<Option<ProjectInfo>> {
        match self.shell.pick_folder() {
            Some(path) => self.open(&path).map(Some),
            None => Ok(None),
        }
    }

    pub fn listen(&self, endpoint: Endpoint) {
        self.listeners.listen(endpoint);
    }

    fn changed(&self) {
        self.listeners.notify(RECENT_CHANGED, Value::Null);
    }

    /// Adds the `project/*` and `recentProjects/*` methods to `router`.
    pub fn serve(self: &Arc<Self>, router: &mut Router) -> Result<()> {
        let this = Arc::clone(self);
        router.request("recentProjects/list", move |params, _context| {
            let params: ListParams = if params.is_null() {
                ListParams::default()
            } else {
                from_value(params)?
            };
            to_value(&this.recent.search(&params.query)?)
        })?;
        let this = Arc::clone(self);
        router.request("recentProjects/remove", move |params, _context| {
            let params: PathParams = from_value(params)?;
            this.recent.remove(&params.path)?;
            this.changed();
            Ok(Value::Null)
        })?;
        let this = Arc::clone(self);
        router.request("recentProjects/setPinned", move |params, _context| {
            let params: PinParams = from_value(params)?;
            this.recent.set_pinned(&params.path, params.pinned)?;
            this.changed();
            Ok(Value::Null)
        })?;
        let this = Arc::clone(self);
        router.request("project/open", move |params, _context| {
            let params: PathParams = from_value(params)?;
            to_value(&this.open(Path::new(&params.path))?)
        })?;
        let this = Arc::clone(self);
        router.request("project/pickAndOpen", move |_params, _context| {
            Ok(json!({ "project": this.pick_and_open()? }))
        })?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "projects_test.rs"]
mod tests;
