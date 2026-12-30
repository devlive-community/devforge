//! Notices plugins show at the top of a window's editor area: a line of text with up to
//! [`MAX_ACTIONS`] buttons, such as "This project needs JDK 21. [Download] [Choose…]".
//!
//! A plugin's code shows one with the notification `ui/notice`
//! (`{window, id, tone?, message, params?, actions?: [{id, label, primary?}]}`); the same `id`
//! replaces it, and `ui/clearNotice` (`{window, id}`) takes it away. Without `window` the notice
//! shows in every window, those opened later too, until a button or the close button in any of
//! them takes it away (or `ui/clearNotice` without `window`). With `project` in place of
//! `window` (a project, or anything in it) it shows in the windows of that project, or in all
//! when no window shows it. `message` and `label` are
//! keys in the plugin's messages, `params` fill their placeholders. An action with
//! `settings: <page id>` opens that settings page and leaves the notice where it is; with
//! `ownSettings` the page adds a button to the plugin's own settings.
//!
//! A language server the user has to install is told by the core ([`Notices::missing_server`])
//! for every plugin alike; closed once, it is not told again until the program starts anew.
//!
//! The page lists them with `notices/list` (`[{plugin, id, tone, message, params, actions}]`)
//! and hears of changes from `notices/changed`. A button press is `notices/act`
//! (`{plugin, id, action}`) and the close button `notices/dismiss` (`{plugin, id}`); either takes
//! the notice away and tells its plugin with [`ACTION_EVENT`] (`{window, id, action}`) or
//! [`DISMISSED_EVENT`] (`{window, id}`). A plugin that stops takes its notices with it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use devforge_base::{Error, PluginId, Result};
use devforge_protocol::Router;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::language_servers::Lack;
use crate::plugins::Plugins;
use crate::sessions::{Windows, from_value};

/// Sent to a window's page when its notices change.
pub const CHANGED: &str = "notices/changed";
/// The event a plugin gets when the user presses one of its notice's buttons.
pub const ACTION_EVENT: &str = "platform.notice.action";
/// The event a plugin gets when the user closes one of its notices.
pub const DISMISSED_EVENT: &str = "platform.notice.dismissed";
/// Buttons one notice may have.
pub const MAX_ACTIONS: usize = 3;
/// Where notices shown in every window are kept.
const EVERYWHERE: &str = "";
/// Begins the ids of the notices about missing language servers.
const SERVER: &str = "missing-server:";
/// Begins the place where those of a project are kept; no window is called so.
const PROJECT: &str = "project:";

/// Where a notice is kept: its window, the windows of its project, or all.
fn place(window: Option<String>, project: Option<&Path>) -> String {
    match (window, project) {
        (Some(window), _) => window,
        (None, Some(project)) => format!("{PROJECT}{}", project.display()),
        (None, None) => EVERYWHERE.to_string(),
    }
}

type ProjectOf = dyn Fn(&str) -> Option<PathBuf> + Send + Sync;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Tone {
    #[default]
    Info,
    Warning,
    Danger,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NoticeAction {
    pub id: String,
    /// Key in the plugin's messages.
    pub label: String,
    #[serde(default)]
    pub primary: bool,
    /// A settings page the button opens (its id) instead of telling the plugin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Notice {
    pub plugin: PluginId,
    pub id: String,
    pub tone: Tone,
    /// Key in the plugin's messages.
    pub message: String,
    pub params: Map<String, Value>,
    pub actions: Vec<NoticeAction>,
    /// Whether there is a button to the plugin's settings.
    #[serde(default)]
    pub own_settings: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Shown {
    #[serde(default)]
    window: Option<String>,
    /// A project, or a folder or file in it.
    #[serde(default)]
    project: Option<PathBuf>,
    id: String,
    #[serde(default)]
    tone: Tone,
    message: String,
    #[serde(default)]
    params: Map<String, Value>,
    #[serde(default)]
    actions: Vec<NoticeAction>,
    #[serde(default)]
    own_settings: bool,
}

#[derive(Debug, Deserialize)]
struct Cleared {
    #[serde(default)]
    window: Option<String>,
    #[serde(default)]
    project: Option<PathBuf>,
    id: String,
}

#[derive(Debug, Deserialize)]
struct Pressed {
    plugin: PluginId,
    id: String,
    action: String,
}

#[derive(Debug, Deserialize)]
struct Closed {
    plugin: PluginId,
    id: String,
}

pub struct Notices {
    windows: Arc<Windows>,
    /// The project a window shows.
    projects: OnceLock<Box<ProjectOf>>,
    /// For telling plugins what the user did; weak, as the plugins hold this.
    plugins: Mutex<Weak<Plugins>>,
    shown: Mutex<BTreeMap<String, Vec<Notice>>>,
    /// The missing servers the user does not want to hear of again.
    refused: Mutex<BTreeSet<(PluginId, String)>>,
}

impl std::fmt::Debug for Notices {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Notices")
            .field("shown", &self.shown)
            .finish_non_exhaustive()
    }
}

impl Notices {
    pub fn new(windows: Arc<Windows>) -> Self {
        Self {
            windows,
            projects: OnceLock::new(),
            plugins: Mutex::new(Weak::new()),
            shown: Mutex::new(BTreeMap::new()),
            refused: Mutex::default(),
        }
    }

    pub fn set_plugins(&self, plugins: Weak<Plugins>) {
        *lock(&self.plugins) = plugins;
    }

    /// Who tells the project a window shows.
    pub fn set_projects(&self, projects: impl Fn(&str) -> Option<PathBuf> + Send + Sync + 'static) {
        let _ = self.projects.set(Box::new(projects));
    }

    /// Whether `window` shows the project `path` belongs to.
    fn shows(&self, window: &str, path: &Path) -> bool {
        let root = self.projects.get().and_then(|of| of(window));
        root.is_some_and(|root| path.starts_with(root))
    }

    /// Whether `window` shows what is kept at `place`.
    fn sees(&self, window: &str, place: &str) -> bool {
        match place.strip_prefix(PROJECT) {
            Some(project) => self.shows(window, Path::new(project)),
            None => place == window || place == EVERYWHERE,
        }
    }

    /// `project`, if a window shows it. What belongs to none (a class in a library, say) is
    /// asked in all: whoever asks waits for an answer. Later, a window of another project that
    /// is left over does not get the question.
    fn shown_project(&self, project: Option<PathBuf>) -> Option<PathBuf> {
        let shown = |path: &PathBuf| self.windows.labels().iter().any(|w| self.shows(w, path));
        project.filter(shown)
    }

    /// Handles `ui/notice` and `ui/clearNotice` from `plugin`'s code; other methods are not
    /// its business and return false.
    pub fn plugin_notification(&self, plugin: &PluginId, method: &str, params: Value) -> bool {
        let outcome = match method {
            "ui/notice" => self.show(plugin, params),
            "ui/clearNotice" => from_value::<Cleared>(params).map(|c| {
                if c.window.is_none() && c.project.is_some() {
                    self.remove(EVERYWHERE, plugin, &c.id);
                }
                self.remove(&place(c.window, c.project.as_deref()), plugin, &c.id);
            }),
            _ => return false,
        };
        if let Err(error) = outcome {
            tracing::warn!(%plugin, %error, method, "a plugin sent a malformed notice");
        }
        true
    }

    fn show(&self, plugin: &PluginId, params: Value) -> Result<()> {
        let shown: Shown = from_value(params)?;
        if shown.actions.len() > MAX_ACTIONS {
            return Err(Error::new("notice.too-many-actions").with("max", MAX_ACTIONS.to_string()));
        }
        let notice = Notice {
            plugin: plugin.clone(),
            id: shown.id,
            tone: shown.tone,
            message: shown.message,
            params: shown.params,
            actions: shown.actions,
            own_settings: shown.own_settings,
        };
        let window = place(shown.window, self.shown_project(shown.project).as_deref());
        {
            let mut all = lock(&self.shown);
            let list = all.entry(window.clone()).or_default();
            match list
                .iter_mut()
                .find(|n| n.plugin == notice.plugin && n.id == notice.id)
            {
                Some(old) => *old = notice,
                None => list.push(notice),
            }
        }
        self.changed(&window);
        Ok(())
    }

    /// Tells the windows of `project` that `plugin`'s language server `server` has to be
    /// installed, as `lack` says; without one it is there now.
    pub fn missing_server(
        &self,
        plugin: &PluginId,
        server: &str,
        project: &Path,
        lack: Option<&Lack>,
    ) {
        let id = format!("{SERVER}{server}");
        let outcome = match lack {
            Some(_) if lock(&self.refused).contains(&(plugin.clone(), id.clone())) => Ok(()),
            Some(lack) => self.show(
                plugin,
                json!({ "project": project, "id": id, "message": lack.message,
                    "actions": lack.action.iter().collect::<Vec<_>>(), "ownSettings": true }),
            ),
            None => {
                self.remove(EVERYWHERE, plugin, &id);
                self.remove(&place(None, Some(project)), plugin, &id);
                Ok(())
            }
        };
        if let Err(error) = outcome {
            tracing::warn!(%plugin, %error, "a missing server was not told");
        }
    }

    /// Takes a notice away; whether there was one.
    fn remove(&self, window: &str, plugin: &PluginId, id: &str) -> bool {
        let removed = {
            let mut all = lock(&self.shown);
            let Some(list) = all.get_mut(window) else {
                return false;
            };
            let before = list.len();
            list.retain(|n| !(&n.plugin == plugin && n.id == id));
            before != list.len()
        };
        if removed {
            self.changed(window);
        }
        removed
    }

    /// The notices of `window`, those shown in every window first, oldest first.
    pub fn list(&self, window: &str) -> Vec<Notice> {
        let all = lock(&self.shown);
        // Everywhere is the first in order, then projects.
        let seen = all.iter().filter(|(place, _)| self.sees(window, place));
        let mut list: Vec<Notice> = Vec::new();
        // One asked for several folders of the project is one question.
        for notice in seen.flat_map(|(_, list)| list) {
            if !list
                .iter()
                .any(|n| n.plugin == notice.plugin && n.id == notice.id)
            {
                list.push(notice.clone());
            }
        }
        list
    }

    /// The places where `plugin`'s notice `id` seen in `window` is kept.
    fn holders(&self, window: &str, plugin: &PluginId, id: &str) -> Vec<String> {
        let all = lock(&self.shown);
        let has = |list: &Vec<Notice>| list.iter().any(|n| &n.plugin == plugin && n.id == id);
        all.iter()
            .filter(|(place, list)| self.sees(window, place) && has(list))
            .map(|(place, _)| place.clone())
            .collect()
    }

    /// The user pressed `action` of a notice in `window`.
    pub fn act(&self, window: &str, plugin: &PluginId, id: &str, action: &str) -> Result<()> {
        let offered = self
            .list(window)
            .into_iter()
            .any(|n| &n.plugin == plugin && n.id == id && n.actions.iter().any(|a| a.id == action));
        if !offered {
            return Err(Error::new("notice.not-found").with("id", id));
        }
        for holder in self.holders(window, plugin, id) {
            self.remove(&holder, plugin, id);
        }
        self.tell(
            plugin,
            ACTION_EVENT,
            &json!({ "window": window, "id": id, "action": action }),
        );
        Ok(())
    }

    /// The user closed a notice in `window`.
    pub fn dismiss(&self, window: &str, plugin: &PluginId, id: &str) {
        if id.starts_with(SERVER) {
            lock(&self.refused).insert((plugin.clone(), id.to_string()));
            // Told once for all: the other projects lack the same program.
            let places: Vec<String> = lock(&self.shown).keys().cloned().collect();
            for at in places {
                self.remove(&at, plugin, id);
            }
            return;
        }
        let holders = self.holders(window, plugin, id).into_iter();
        if holders.filter(|at| self.remove(at, plugin, id)).count() > 0 {
            self.tell(
                plugin,
                DISMISSED_EVENT,
                &json!({ "window": window, "id": id }),
            );
        }
    }

    fn tell(&self, plugin: &PluginId, topic: &str, event: &Value) {
        if let Some(plugins) = lock(&self.plugins).upgrade() {
            plugins.send_event(plugin, topic, event);
        }
    }

    /// Keeps only the notices of plugins in `running`.
    pub fn retain_plugins(&self, running: &[PluginId]) {
        let changed: Vec<String> = {
            let mut all = lock(&self.shown);
            all.iter_mut()
                .filter_map(|(window, list)| {
                    let before = list.len();
                    list.retain(|n| running.contains(&n.plugin));
                    (before != list.len()).then(|| window.clone())
                })
                .collect()
        };
        for window in changed {
            self.changed(&window);
        }
    }

    pub fn window_closed(&self, window: &str) {
        if window != EVERYWHERE {
            lock(&self.shown).remove(window);
        }
    }

    fn changed(&self, window: &str) {
        if window == EVERYWHERE || window.starts_with(PROJECT) {
            self.windows.notify_all(CHANGED, Value::Null);
        } else {
            self.windows.notify(window, CHANGED, Value::Null);
        }
    }

    /// Adds `notices/*` of the session of `window` to `router`.
    pub fn serve(self: &Arc<Self>, window: &str, router: &mut Router) -> Result<()> {
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("notices/list", move |_params, _| {
            Ok(serde_json::to_value(this.list(&label)).unwrap_or(Value::Null))
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("notices/act", move |params, _| {
            let p: Pressed = from_value(params)?;
            this.act(&label, &p.plugin, &p.id, &p.action)?;
            Ok(Value::Null)
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("notices/dismiss", move |params, _| {
            let p: Closed = from_value(params)?;
            this.dismiss(&label, &p.plugin, &p.id);
            Ok(Value::Null)
        })?;
        Ok(())
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

#[cfg(test)]
#[path = "plugin_notices_test.rs"]
mod tests;
