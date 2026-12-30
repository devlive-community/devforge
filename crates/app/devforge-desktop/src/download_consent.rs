//! Third-party programs are downloaded only once the user agreed: no plugin fetches one behind
//! their back, and none is part of the installer.
//!
//! What a plugin is about to download is a [`Component`]: a name, what it is for, where it comes
//! from, its size and its licence. `net/download` and `resources/ensure` ask about theirs by
//! themselves; `net/allow` (`{components}` → `{allowed: [bool]}`) asks about several at once. The
//! setting `network.downloads` answers for the user: `ask` (the default), `always` or `never`.
//!
//! The pages list what waits for an answer with `downloads/pending`, hear of changes through
//! `downloads/asked` (the list again) and answer with `downloads/answer {id, allowed: [bool],
//! always?}`. The page in use shows the question; one answer settles it for all windows.
//!
//! An agreed component is not asked about again while the application runs, so that a broken
//! download goes on. Neither is a declined one, unless its component is `wanted`: the user is
//! waiting for it, having started what needs it.
//!
//! Errors: `download.declined` (`name`), `download.not-allowed` (`name`), `download.unasked`
//! (`name`, no window to ask in), `task.cancelled`.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use devforge_base::{CancellationToken, Error, PluginId, Result};
use devforge_plugin_manifest::url_host;
use devforge_protocol::Router;
use devforge_settings::Layer;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::sessions::{Windows, from_value, lock, to_value};
use crate::settings::{DOWNLOADS, SettingsService};

/// Tells the pages what waits for an answer now.
pub const ASKED: &str = "downloads/asked";

/// How often a waiting download looks whether it was cancelled or the setting changed.
const LOOK_EVERY: Duration = Duration::from_millis(200);
/// How long there may be no window to ask in, as while the application starts.
const NO_WINDOW: Duration = Duration::from_secs(30);

/// Something a plugin wants to download.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Component {
    /// What its makers call it, such as `debugpy`.
    pub name: String,
    pub version: Option<String>,
    /// An SPDX expression.
    pub license: Option<String>,
    /// What it is for: a text of the plugin, by key.
    pub why: Option<String>,
    /// The files it is made of.
    pub urls: Vec<String>,
    /// How large they are together, when known.
    pub size: Option<u64>,
    /// The setting that names one of the user's own instead.
    pub setting: Option<String>,
    /// Whether the user waits for it: they are asked again after declining.
    pub wanted: bool,
}

impl Component {
    /// Whether every file of it is among `urls`.
    fn within(&self, urls: &HashSet<String>) -> bool {
        self.urls.iter().all(|url| urls.contains(url))
    }
}

/// A question waiting for its answer.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Question {
    pub id: u64,
    pub plugin: PluginId,
    /// Its name, a text of the plugin by key.
    pub name: String,
    pub components: Vec<Asked>,
}

/// A component as the page shows it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Asked {
    #[serde(flatten)]
    pub component: Component,
    /// The hosts it comes from.
    pub from: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct Answer {
    id: u64,
    allowed: Vec<bool>,
    /// Answers later questions too.
    #[serde(default)]
    always: bool,
}

#[derive(Debug, Default)]
struct State {
    last: u64,
    waiting: Vec<Question>,
    allowed: HashSet<String>,
    /// By the plugin that asked.
    declined: HashMap<String, PluginId>,
}

/// What the setting says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Policy {
    Ask,
    Always,
    Never,
}

type NameOf = dyn Fn(&PluginId) -> Option<String> + Send + Sync;

pub struct DownloadConsent {
    settings: Arc<SettingsService>,
    windows: Arc<Windows>,
    state: Mutex<State>,
    answered: Condvar,
    no_window: Duration,
    /// What a plugin is called.
    names: OnceLock<Box<NameOf>>,
}

impl std::fmt::Debug for DownloadConsent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DownloadConsent")
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

impl DownloadConsent {
    pub fn new(settings: Arc<SettingsService>, windows: Arc<Windows>) -> Self {
        Self {
            settings,
            windows,
            state: Mutex::default(),
            answered: Condvar::new(),
            no_window: NO_WINDOW,
            names: OnceLock::new(),
        }
    }

    /// Where the names of plugins come from.
    pub fn set_names(&self, names: impl Fn(&PluginId) -> Option<String> + Send + Sync + 'static) {
        let _ = self.names.set(Box::new(names));
    }

    /// The same, giving up after `wait` without a window.
    #[cfg(test)]
    fn without_window(mut self, wait: Duration) -> Self {
        self.no_window = wait;
        self
    }

    fn policy(&self) -> Policy {
        match self.settings.settings().get(DOWNLOADS) {
            Some(Value::String(value)) if value == "always" => Policy::Always,
            Some(Value::String(value)) if value == "never" => Policy::Never,
            _ => Policy::Ask,
        }
    }

    /// Fails unless the user lets `plugin` download `component`; waits for their answer,
    /// with `waiting` told what is asked about.
    pub fn require(
        &self,
        plugin: &PluginId,
        component: Component,
        cancel: &CancellationToken,
        waiting: &dyn Fn(&str),
    ) -> Result<()> {
        let name = component.name.clone();
        if self.ask(plugin, vec![component], cancel, waiting)? == [true] {
            return Ok(());
        }
        let code = if self.policy() == Policy::Never {
            "download.not-allowed"
        } else {
            "download.declined"
        };
        Err(Error::new(code).with("name", name))
    }

    /// Which of `components` `plugin` may download; waits for the user's answer, with
    /// `waiting` told what is asked about.
    pub fn ask(
        &self,
        plugin: &PluginId,
        components: Vec<Component>,
        cancel: &CancellationToken,
        waiting: &dyn Fn(&str),
    ) -> Result<Vec<bool>> {
        let began = Instant::now();
        let mut told = false;
        let mut state = lock(&self.state);
        for component in components.iter().filter(|component| component.wanted) {
            for url in &component.urls {
                state.declined.remove(url);
            }
        }
        let mut asked = None;
        loop {
            let settled = match self.policy() {
                Policy::Always => Some(vec![true; components.len()]),
                Policy::Never => Some(vec![false; components.len()]),
                Policy::Ask => {
                    let answer = |component: &Component| {
                        if component.within(&state.allowed) {
                            Some(true)
                        } else {
                            let declined = |url: &String| state.declined.contains_key(url);
                            component.urls.iter().any(declined).then_some(false)
                        }
                    };
                    components.iter().map(answer).collect()
                }
            };
            let stop = if let Some(settled) = settled {
                Some(Ok(settled))
            } else if cancel.is_cancelled() {
                Some(Err(Error::new("task.cancelled")))
            } else if self.windows.labels().is_empty() && began.elapsed() >= self.no_window {
                let name = components.first().map(|one| one.name.clone());
                Some(Err(
                    Error::new("download.unasked").with("name", name.unwrap_or_default())
                ))
            } else {
                None
            };
            if let Some(stop) = stop {
                if let Some(id) = asked {
                    let before = state.waiting.len();
                    state.waiting.retain(|question| question.id != id);
                    if state.waiting.len() != before {
                        self.tell(&state);
                    }
                }
                return stop;
            }
            if !std::mem::replace(&mut told, true) {
                let names: Vec<&str> = components.iter().map(|one| one.name.as_str()).collect();
                waiting(&names.join(", "));
            }
            if asked.is_none() {
                // What another question already asks about is answered with it.
                let open: Vec<&Component> = components
                    .iter()
                    .filter(|component| {
                        let known = |url: &String| {
                            state.allowed.contains(url)
                                || state.declined.contains_key(url)
                                || state.waiting.iter().any(|question| {
                                    let asks = |one: &Asked| one.component.urls.contains(url);
                                    question.components.iter().any(asks)
                                })
                        };
                        !component.urls.iter().all(known)
                    })
                    .collect();
                if !open.is_empty() {
                    let components = open.into_iter().map(shown).collect();
                    state.last += 1;
                    let id = state.last;
                    asked = Some(id);
                    state.waiting.push(Question {
                        id,
                        plugin: plugin.clone(),
                        name: self
                            .names
                            .get()
                            .and_then(|names| names(plugin))
                            .unwrap_or_else(|| plugin.to_string()),
                        components,
                    });
                    self.tell(&state);
                }
            }
            state = self
                .answered
                .wait_timeout(state, LOOK_EVERY)
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .0;
        }
    }

    /// The user starts a failed task of `plugin` again: they are asked again about what they
    /// declined.
    pub fn ask_again(&self, plugin: &PluginId) {
        lock(&self.state).declined.retain(|_, of| of != plugin);
    }

    fn tell(&self, state: &State) {
        self.windows.notify_all(ASKED, json!(state.waiting));
    }

    fn answer(&self, answer: &Answer) -> Result<()> {
        if answer.always {
            let always = Some(json!("always"));
            self.settings
                .settings()
                .set(Layer::User, DOWNLOADS, always)?;
        }
        let mut state = lock(&self.state);
        // Another window may have answered it already.
        let Some(at) = state.waiting.iter().position(|one| one.id == answer.id) else {
            return Ok(());
        };
        let question = state.waiting.remove(at);
        for (at, asked) in question.components.into_iter().enumerate() {
            let allowed = answer.allowed.get(at).copied().unwrap_or(false);
            for url in asked.component.urls {
                if allowed {
                    state.declined.remove(&url);
                    state.allowed.insert(url);
                } else {
                    state.declined.insert(url, question.plugin.clone());
                }
            }
        }
        self.tell(&state);
        drop(state);
        self.answered.notify_all();
        Ok(())
    }

    /// Serves the pages: `downloads/pending` and `downloads/answer`.
    pub fn serve(self: &Arc<Self>, router: &mut Router) -> Result<()> {
        let this = Arc::clone(self);
        router.request("downloads/pending", move |_params, _context| {
            to_value(&lock(&this.state).waiting)
        })?;
        let this = Arc::clone(self);
        router.request("downloads/answer", move |params, _context| {
            let answer: Answer = from_value(params)?;
            this.answer(&answer)?;
            Ok(Value::Null)
        })?;
        Ok(())
    }
}

fn shown(component: &Component) -> Asked {
    let mut from: Vec<String> = Vec::new();
    for host in component.urls.iter().filter_map(|url| url_host(url)) {
        if !from.contains(&host) {
            from.push(host);
        }
    }
    Asked {
        component: component.clone(),
        from,
    }
}

#[cfg(test)]
#[path = "download_consent_test.rs"]
mod tests;
