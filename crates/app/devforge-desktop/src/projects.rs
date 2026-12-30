//! Opening projects. A project is a directory; each open project has its own window. Whatever
//! needs the windowing system (the folder picker, windows) goes through [`Shell`], so the
//! rules here run without one.

use std::fmt::Debug;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use devforge_base::{Error, Result};
use devforge_protocol::{Endpoint, Router};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::recent::{RecentProjects, project_name};
use crate::remote::Reach;
use crate::sessions::{Listeners, from_value, to_value};
use crate::window_projects::Pages;

/// Project windows are labelled `project-<n>`.
pub const PROJECT_WINDOW_PREFIX: &str = "project-";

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
    /// Asks the user where to save a file, offering `name`; `None` if they cancel.
    fn save_file(&self, name: &str) -> Option<PathBuf>;
    /// Shows `project` in its window, creating the window or focusing the one it has.
    fn show_project(&self, project: &ProjectInfo) -> Result<()>;
    /// Shows the project `path` of the computer `reach` reaches, whose core runs there.
    fn show_remote(&self, _reach: &Reach, _path: &str) -> Result<()> {
        Err(Error::new("remote.unavailable"))
    }
    /// The directory of the project shown in `window`, if it shows one.
    fn project_of(&self, window: &str) -> Option<PathBuf>;
    /// Which projects share a window, where that is possible.
    fn pages(&self) -> Option<Arc<Pages>> {
        None
    }
    /// Shows `project` in the window of the page `beside`, or where it is open already.
    fn add_page(&self, _beside: &str, _project: &ProjectInfo) -> Result<()> {
        Err(Error::new("window.projects-unavailable"))
    }
    /// Closes the window labelled `window`; a project added to another's window only leaves it.
    fn close_window(&self, window: &str) -> Result<()>;
    /// Ends the application.
    fn quit(&self);
    /// Has the computer the windows are on change their size, if that is another one.
    fn zoom(&self, _zoom: crate::zoom::Zoom) -> Option<Result<()>> {
        None
    }
    /// Opens `url` (an `http` or `https` address, checked before) in the user's browser.
    fn open_url(&self, url: &str) -> Result<()>;

    /// Opens `url`, where the user signs in; their browser comes back to `port` of this
    /// computer, which a window elsewhere has to pass on.
    fn open_sign_in(&self, url: &str, _port: u16) -> Result<()> {
        self.open_url(url)
    }
    /// Tells the user of something in `window` while they look elsewhere: the system's own
    /// notice, and its sign that a window wants attention. Where there is none, nothing.
    fn notify(&self, _window: &str, _title: &str, _body: &str) -> Result<()> {
        Ok(())
    }
    /// Opens the file at `path` with the system's program for it.
    fn open_file(&self, _path: &Path) -> Result<()> {
        Err(Error::new("remote.unavailable"))
    }
    /// Shows `path` in the system's file manager (Finder, Explorer…), selected.
    fn reveal(&self, path: &Path) -> Result<()>;
    /// Moves `paths` to the system's trash, where the user can get them back.
    fn trash(&self, paths: &[PathBuf]) -> Result<()>;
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

    /// The project in the directory at `path`.
    pub fn check(path: &Path) -> Result<ProjectInfo> {
        let missing = || Error::new("project.not-found").with("path", path.display().to_string());
        let path = devforge_base::path::canonical(path).map_err(|_| missing())?;
        if !path.is_dir() {
            return Err(
                Error::new("project.not-a-directory").with("path", path.display().to_string())
            );
        }
        Ok(ProjectInfo {
            path: path.display().to_string(),
            name: project_name(&path),
        })
    }

    /// Opens the directory at `path` and puts it at the top of the recent projects.
    pub fn open(&self, path: &Path) -> Result<ProjectInfo> {
        let project = Self::check(path)?;
        self.shell.show_project(&project)?;
        self.opened(Path::new(&project.path))?;
        Ok(project)
    }

    /// Puts the project at `path` at the top of the recent ones.
    pub fn opened(&self, path: &Path) -> Result<()> {
        self.recent.opened(path)?;
        self.changed();
        Ok(())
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
    pub fn serve(self: &Arc<Self>, window: &str, router: &mut Router) -> Result<()> {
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
        let this = Arc::clone(self);
        router.request("shell/openUrl", move |params, _context| {
            #[derive(Deserialize)]
            struct Args {
                url: String,
            }
            let Args { url } = from_value(params)?;
            this.open_url(&url)?;
            Ok(Value::Null)
        })?;
        let this = Arc::clone(self);
        let shown = window.to_string();
        router.request("shell/notify", move |params, _context| {
            #[derive(Deserialize)]
            struct Args {
                title: String,
                #[serde(default)]
                body: String,
            }
            let Args { title, body } = from_value(params)?;
            this.shell
                .notify(&shown, &one_line(&title), &one_line(&body))?;
            Ok(Value::Null)
        })?;
        let this = Arc::clone(self);
        let shown = window.to_string();
        router.request("shell/pickFile", move |_params, _context| {
            let project = this.shell.project_of(&shown);
            Ok(json!({ "path": this.shell.pick_file(project.as_deref()) }))
        })?;
        let this = Arc::clone(self);
        router.request("shell/pickFolder", move |_params, _context| {
            Ok(json!({ "path": this.shell.pick_folder() }))
        })?;
        let this = Arc::clone(self);
        router.request("shell/saveFile", move |params, _context| {
            #[derive(Deserialize)]
            struct Args {
                name: String,
            }
            let Args { name } = from_value(params)?;
            Ok(json!({ "path": this.shell.save_file(&name) }))
        })?;
        // The user says where; the page never names a path itself.
        let this = Arc::clone(self);
        router.request("shell/saveText", move |params, _context| {
            #[derive(Deserialize)]
            struct Args {
                name: String,
                text: String,
            }
            let Args { name, text } = from_value(params)?;
            let path = this.shell.save_file(&name);
            if let Some(path) = &path {
                std::fs::write(path, text).map_err(|e| {
                    Error::new("shell.save-failed")
                        .with("path", path.display().to_string())
                        .with("reason", e.to_string())
                })?;
            }
            Ok(json!({ "path": path }))
        })?;
        let this = Arc::clone(self);
        router.request("shell/savePicture", move |params, _context| {
            #[derive(Deserialize)]
            struct Args {
                name: String,
                data: String,
            }
            let Args { name, data } = from_value(params)?;
            // Only pictures the page drew are written, not whatever it sends.
            let picture = BASE64
                .decode(data)
                .ok()
                .filter(|bytes| bytes.starts_with(PNG))
                .ok_or_else(|| Error::new("shell.picture-invalid"))?;
            let path = this.shell.save_file(&name);
            if let Some(path) = &path {
                std::fs::write(path, picture).map_err(|e| {
                    Error::new("shell.save-failed")
                        .with("path", path.display().to_string())
                        .with("reason", e.to_string())
                })?;
            }
            Ok(json!({ "path": path }))
        })?;
        Ok(())
    }
}

impl Projects {
    /// Opens `url` in the user's browser: `http` and `https` addresses only, so a page cannot
    /// start programs through other schemes. Errors: `shell.url-invalid` (`url`).
    pub fn open_url(&self, url: &str) -> Result<()> {
        Self::web(url)?;
        self.shell.open_url(url)
    }

    /// [`Projects::open_url`] for a sign-in that comes back to `port` of this computer. Errors:
    /// `shell.url-invalid` (`url`), and in a remote project `mcp.sign-in-port` (`port`).
    pub fn open_sign_in(&self, url: &str, port: u16) -> Result<()> {
        Self::web(url)?;
        self.shell.open_sign_in(url, port)
    }

    fn web(url: &str) -> Result<()> {
        let lower = url.to_ascii_lowercase();
        let web = (lower.starts_with("https://") || lower.starts_with("http://"))
            && devforge_plugin_manifest::url_host(url).is_some()
            && !url.chars().any(|c| c.is_control() || c == ' ' || c == '"');
        if !web {
            return Err(Error::new("shell.url-invalid").with("url", url));
        }
        Ok(())
    }
}

/// What a PNG file begins with.
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

/// The longest a line of a notice gets.
const NOTICE_CHARS: usize = 200;

/// `text` as one line a notice has room for.
fn one_line(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= NOTICE_CHARS {
        return line;
    }
    let kept: String = line.chars().take(NOTICE_CHARS - 1).collect();
    format!("{kept}…")
}

#[cfg(test)]
#[path = "projects_test.rs"]
mod tests;
