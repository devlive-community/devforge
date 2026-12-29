//! The projects open in the IDE's windows and the notices the plugin shows them: "This project
//! needs JDK 21, which is not on this machine. [Download Eclipse Temurin 21.0.9] [Choose…]".
//!
//! A window that shows a project ([`devforge_process_sdk::PROJECT_OPENED`]) has its project
//! checked ([`crate::project::check`]) off the plugin's thread. For each kind nothing installed
//! meets, the window gets the notice `missing-<kind>`:
//!
//! - **Download** installs the offered package as a background task; when it is in, the
//!   windows still missing something are checked again, which gives them the new toolchain and
//!   takes the notice away.
//! - **Choose…** opens the plugin's settings page (`toolchains`).
//! - Closing the notice keeps it away from that window until the project opens again.
//!
//! Until the first check of a project that opened knows what this machine has for it, whoever
//! asks for its toolchain waits ([`Watch::wait_checked`]): a program started right away would
//! else run with another JDK than the project's.
//!
//! New toolchains (added, detected, installed) check the windows still missing one again.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use devforge_base::{Error, Result};
use devforge_process_sdk::Host;
use serde_json::{Value, json};

use crate::model::{ToolchainId, ToolchainKind};
use crate::project::{self, Offer, Outcome, Provider, Providers};
use crate::registry::Registry;

/// The settings page the plugin contributes.
pub const SETTINGS_PAGE: &str = "toolchains";

/// The notice of a kind missing in a window.
pub fn notice_id(kind: &ToolchainKind) -> String {
    format!("missing-{kind}")
}

/// A kind missing in a window: what the notice offers.
#[derive(Debug, Clone)]
struct Missing {
    offer: Option<Offer>,
}

#[derive(Debug, Default)]
struct State {
    /// The project of each window.
    open: BTreeMap<String, PathBuf>,
    /// What each window is missing, by kind.
    missing: BTreeMap<(String, ToolchainKind), Missing>,
    /// Notices the user closed, until the project opens again.
    dismissed: BTreeSet<(String, ToolchainKind)>,
    /// Kinds detected in this run of the plugin.
    detected: BTreeSet<ToolchainKind>,
    /// What plugins were told a project uses, for them to hear when that changes.
    answered: BTreeMap<(String, String, ToolchainKind), Option<ToolchainId>>,
    /// Projects whose first check goes on, by how many windows opened them.
    checking: BTreeMap<String, usize>,
}

/// The plugin's view of the open projects; shared with its background threads.
#[derive(Debug, Default, Clone)]
pub struct Watch {
    state: Arc<Mutex<State>>,
    /// Told when a first check knows what the machine has.
    checked: Arc<Condvar>,
}

/// A first check that goes on, until it is dropped.
struct Checking {
    watch: Watch,
    project: String,
}

impl Drop for Checking {
    fn drop(&mut self) {
        let mut state = self.watch.state();
        if let Some(count) = state.checking.get_mut(&self.project) {
            *count -= 1;
            if *count == 0 {
                state.checking.remove(&self.project);
            }
        }
        drop(state);
        self.watch.checked.notify_all();
    }
}

/// The providers, reached through the IDE.
#[derive(Debug)]
pub struct HostProviders<'a> {
    pub host: &'a Host,
    pub registry: &'a Registry,
}

impl HostProviders<'_> {
    fn all(&self) -> Result<Vec<(Provider, Value)>> {
        Ok(self
            .host
            .extensions(crate::PROVIDER_POINT)?
            .into_iter()
            .filter(|p| p.callable)
            .filter_map(|p| {
                let kind = ToolchainKind::new(p.data.get("kind")?.as_str()?).ok()?;
                let files = p.data.get("files").and_then(Value::as_array);
                let files = files.into_iter().flatten().filter_map(Value::as_str);
                let provider = Provider {
                    plugin: p.plugin,
                    id: p.id,
                    kind,
                    files: files.map(String::from).collect(),
                };
                Some((provider, p.data))
            })
            .collect())
    }

    /// How the providers of `kind` call what they provide (`product` in their contribution:
    /// `JDK`, `Maven`), else the kind.
    pub fn product(&self, kind: &ToolchainKind) -> String {
        self.all()
            .ok()
            .and_then(|all| {
                all.into_iter().find_map(|(provider, data)| {
                    (provider.kind == *kind)
                        .then(|| data.get("product")?.as_str().map(String::from))
                        .flatten()
                })
            })
            .unwrap_or_else(|| kind.to_string())
    }
}

impl Providers for HostProviders<'_> {
    fn list(&self) -> Result<Vec<Provider>> {
        Ok(self
            .all()?
            .into_iter()
            .map(|(provider, _)| provider)
            .collect())
    }

    fn requirements(&self, provider: &Provider, project: &Path) -> Result<Value> {
        self.host.call_extension(
            crate::PROVIDER_POINT,
            &provider.plugin,
            provider.id.as_deref(),
            "requirements",
            json!({ "project": project }),
        )
    }

    fn detect(&self, kind: &ToolchainKind) -> Result<()> {
        crate::detect_into(self.host, self.registry, Some(kind)).map(|_| ())
    }

    fn list_remote(&self, kind: &ToolchainKind, query: &Value) -> Result<Vec<Value>> {
        let found = crate::ToolchainsPlugin::list_remote(self.host, kind, query)?;
        Ok(found
            .get("packages")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default())
    }
}

impl Watch {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// The first check of `project` starts.
    fn start_checking(&self, project: &Path) -> Checking {
        let project = project.display().to_string();
        *self.state().checking.entry(project.clone()).or_default() += 1;
        Checking {
            watch: self.clone(),
            project,
        }
    }

    /// Waits, at most `limit`, while the first check of `project` goes on.
    pub fn wait_checked(&self, project: &str, limit: Duration) {
        let waited = self
            .checked
            .wait_timeout_while(self.state(), limit, |state| {
                state.checking.contains_key(project)
            });
        if waited.is_ok_and(|(_, waited)| waited.timed_out()) {
            log("a project was not checked in time");
        }
    }

    /// `plugin` asked what `project` uses of `kind`, and hears when that changes.
    pub fn asked(&self, registry: &Registry, plugin: &str, project: &str, kind: &ToolchainKind) {
        let Ok(used) = used(registry, project, kind) else {
            return;
        };
        let key = (plugin.to_string(), project.to_string(), kind.clone());
        self.state().answered.insert(key, used);
    }

    /// Those that asked, and now would be told something else: `(plugin, project, kind)`.
    pub fn outdated(&self, registry: &Registry) -> Vec<(String, String, ToolchainKind)> {
        let answered = self.state().answered.clone();
        let mut outdated = Vec::new();
        for (key, before) in answered {
            match used(registry, &key.1, &key.2) {
                Ok(now) if now != before => {
                    self.state().answered.insert(key.clone(), now);
                    outdated.push(key);
                }
                _ => {}
            }
        }
        outdated
    }

    /// Tells the plugins that asked which projects use another toolchain now.
    pub fn tell(&self, host: &Host, registry: &Registry) {
        for (plugin, project, kind) in self.outdated(registry) {
            let _ = host.note_caller(&plugin, json!({ "project": project, "kind": kind }));
        }
    }

    /// Window `window` shows `project`: checks it in the background.
    pub fn opened(
        &self,
        host: &Host,
        registry: Option<Arc<Registry>>,
        window: &str,
        project: PathBuf,
    ) {
        {
            let mut state = self.state();
            state.open.insert(window.to_string(), project.clone());
            state.dismissed.retain(|(w, _)| w != window);
        }
        let Some(registry) = registry else {
            return;
        };
        let first = self.start_checking(&project);
        let (watch, host, window) = (self.clone(), host.clone(), window.to_string());
        let started = std::thread::Builder::new()
            .name("toolchains-project".into())
            .spawn(move || watch.check_first(&host, &registry, &window, Some(first)));
        if let Err(error) = started {
            log(&format!("project check not started: {error}"));
        }
    }

    /// The window closed.
    pub fn closed(&self, window: &str) {
        let mut state = self.state();
        state.open.remove(window);
        state.missing.retain(|(w, _), _| w != window);
        state.dismissed.retain(|(w, _)| w != window);
    }

    /// Checks the project of `window` and shows or takes away its notices.
    pub fn check(&self, host: &Host, registry: &Registry, window: &str) {
        self.check_first(host, registry, window, None);
    }

    /// [`Self::check`]; `first` is let go as soon as the toolchains of this machine are given.
    fn check_first(&self, host: &Host, registry: &Registry, window: &str, first: Option<Checking>) {
        let Some(project) = self.state().open.get(window).cloned() else {
            return;
        };
        let providers = HostProviders { host, registry };
        let mut detected = std::mem::take(&mut self.state().detected);
        let outcomes = project::assign(registry, &providers, &project, &mut detected);
        self.state().detected.extend(detected);
        drop(first);
        let mut outcomes = match outcomes {
            Ok(outcomes) => outcomes,
            Err(error) => {
                log(&format!("project check failed: {}", error.code()));
                return;
            }
        };
        project::add_offers(&providers, &mut outcomes);
        for outcome in outcomes {
            let kind = outcome.requirement().requirement.kind.clone();
            let key = (window.to_string(), kind.clone());
            match outcome {
                Outcome::Kept { .. } | Outcome::Bound { .. } => {
                    let had = self.state().missing.remove(&key).is_some();
                    if had {
                        let _ = host.clear_notice(window, &notice_id(&kind));
                    }
                }
                Outcome::Missing { requirement, offer } => {
                    if self.state().dismissed.contains(&key) {
                        continue;
                    }
                    let product = providers.product(&kind);
                    let _ = host.notice(
                        window,
                        notice(&kind, &product, &requirement, offer.as_ref()),
                    );
                    self.state().missing.insert(key, Missing { offer });
                }
            }
        }
        self.tell(host, registry);
    }

    /// Checks the project of `window` in the background after its choice of `kind` changed, and
    /// tells the page and who asked for it.
    pub fn checked_again(
        &self,
        host: &Host,
        registry: Arc<Registry>,
        window: &str,
        kind: &ToolchainKind,
    ) {
        let (watch, host) = (self.clone(), host.clone());
        let (window, kind) = (window.to_string(), kind.clone());
        let started = std::thread::Builder::new()
            .name("toolchains-choice".into())
            .spawn(move || {
                watch.check(&host, &registry, &window);
                let _ = host.emit(None, crate::CHANGED, json!({ "kind": kind }));
            });
        if let Err(error) = started {
            log(&format!("project check not started: {error}"));
        }
    }

    /// Checks again every window still missing a toolchain.
    pub fn recheck(&self, host: &Host, registry: &Registry) {
        let windows: BTreeSet<String> = self
            .state()
            .missing
            .keys()
            .map(|(window, _)| window.clone())
            .collect();
        for window in windows {
            self.check(host, registry, &window);
        }
        self.tell(host, registry);
    }

    /// The download a window's notice for `kind` offers, if it is still shown.
    pub fn offer(&self, window: &str, kind: &ToolchainKind) -> Option<Offer> {
        self.state()
            .missing
            .get(&(window.to_string(), kind.clone()))
            .and_then(|missing| missing.offer.clone())
    }

    /// The user closed the notice of `kind` in `window`.
    pub fn dismissed(&self, window: &str, kind: ToolchainKind) {
        let mut state = self.state();
        state.missing.remove(&(window.to_string(), kind.clone()));
        state.dismissed.insert((window.to_string(), kind));
    }
}

/// The toolchain of `kind` for `project`: its own, else the default.
fn used(registry: &Registry, project: &str, kind: &ToolchainKind) -> Result<Option<ToolchainId>> {
    let used = match project::bound(registry, project, kind)? {
        Some(own) => Some(own),
        None => registry.default_of(kind)?,
    };
    Ok(used.map(|toolchain| toolchain.id))
}

/// The kind a notice id is about.
pub fn notice_kind(id: &str) -> Result<ToolchainKind> {
    let kind = id
        .strip_prefix("missing-")
        .ok_or_else(|| Error::new("toolchains.notice-unknown").with("id", id))?;
    ToolchainKind::new(kind)
}

/// The notice for a kind nothing installed meets.
pub fn notice(
    kind: &ToolchainKind,
    product: &str,
    requirement: &project::ProjectRequirement,
    offer: Option<&Offer>,
) -> Value {
    let version = if requirement.at_least() {
        requirement.download_version()
    } else {
        None
    }
    .unwrap_or_else(|| requirement.requirement.version.to_string());
    let message = if requirement.at_least() {
        "notice.missing-at-least"
    } else {
        "notice.missing"
    };
    let file = requirement
        .source
        .as_ref()
        .map(|source| source.file.clone())
        .unwrap_or_default();
    let mut actions = Vec::new();
    if offer.is_some() {
        actions.push(json!({ "id": "download", "label": "notice.download", "primary": true }));
    }
    actions.push(json!({ "id": "choose", "label": "notice.choose", "settings": format!("{SETTINGS_PAGE}#{kind}") }));
    json!({
        "id": notice_id(kind),
        "tone": "warning",
        "message": message,
        "params": {
            "product": product,
            "version": version,
            "file": file,
            "name": offer.map(|o| o.name.clone()).unwrap_or_default(),
        },
        "actions": actions,
    })
}

/// The plugin's stderr goes to the IDE's log.
fn log(text: &str) {
    eprintln!("toolchains: {text}");
}

#[cfg(test)]
#[path = "watch_test.rs"]
mod tests;
