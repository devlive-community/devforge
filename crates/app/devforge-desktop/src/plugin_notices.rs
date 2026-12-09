//! Notices plugins show at the top of a window's editor area: a line of text with up to
//! [`MAX_ACTIONS`] buttons, such as "This project needs JDK 21. [Download] [Choose…]".
//!
//! A plugin's code shows one with the notification `ui/notice`
//! (`{window, id, tone?, message, params?, actions?: [{id, label, primary?}]}`); the same `id`
//! replaces it, and `ui/clearNotice` (`{window, id}`) takes it away. Without `window` the notice
//! shows in every window, those opened later too, until a button or the close button in any of
//! them takes it away (or `ui/clearNotice` without `window`). `message` and `label` are
//! keys in the plugin's messages, `params` fill their placeholders. An action with
//! `settings: <page id>` opens that settings page and leaves the notice where it is.
//!
//! The page lists them with `notices/list` (`[{plugin, id, tone, message, params, actions}]`)
//! and hears of changes from `notices/changed`. A button press is `notices/act`
//! (`{plugin, id, action}`) and the close button `notices/dismiss` (`{plugin, id}`); either takes
//! the notice away and tells its plugin with [`ACTION_EVENT`] (`{window, id, action}`) or
//! [`DISMISSED_EVENT`] (`{window, id}`). A plugin that stops takes its notices with it.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, Weak};

use devforge_base::{Error, PluginId, Result};
use devforge_protocol::Router;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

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
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Shown {
    #[serde(default)]
    window: Option<String>,
    id: String,
    #[serde(default)]
    tone: Tone,
    message: String,
    #[serde(default)]
    params: Map<String, Value>,
    #[serde(default)]
    actions: Vec<NoticeAction>,
}

#[derive(Debug, Deserialize)]
struct Cleared {
    #[serde(default)]
    window: Option<String>,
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

#[derive(Debug)]
pub struct Notices {
    windows: Arc<Windows>,
    /// For telling plugins what the user did; weak, as the plugins hold this.
    plugins: Mutex<Weak<Plugins>>,
    shown: Mutex<BTreeMap<String, Vec<Notice>>>,
}

impl Notices {
    pub fn new(windows: Arc<Windows>) -> Self {
        Self {
            windows,
            plugins: Mutex::new(Weak::new()),
            shown: Mutex::new(BTreeMap::new()),
        }
    }

    pub fn set_plugins(&self, plugins: Weak<Plugins>) {
        *lock(&self.plugins) = plugins;
    }

    /// Handles `ui/notice` and `ui/clearNotice` from `plugin`'s code; other methods are not
    /// its business and return false.
    pub fn plugin_notification(&self, plugin: &PluginId, method: &str, params: Value) -> bool {
        let outcome = match method {
            "ui/notice" => self.show(plugin, params),
            "ui/clearNotice" => from_value::<Cleared>(params).map(|c| {
                self.remove(c.window.as_deref().unwrap_or(EVERYWHERE), plugin, &c.id);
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
        };
        let window = shown.window.unwrap_or_default();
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
        let mut list = all.get(EVERYWHERE).cloned().unwrap_or_default();
        if window != EVERYWHERE {
            list.extend(all.get(window).cloned().unwrap_or_default());
        }
        list
    }

    /// Where `plugin`'s notice `id` seen in `window` is kept: that window, or everywhere.
    fn holder(&self, window: &str, plugin: &PluginId, id: &str) -> Option<String> {
        let all = lock(&self.shown);
        [window, EVERYWHERE].into_iter().find_map(|holder| {
            all.get(holder)?
                .iter()
                .any(|n| &n.plugin == plugin && n.id == id)
                .then(|| holder.to_string())
        })
    }

    /// The user pressed `action` of a notice in `window`.
    pub fn act(&self, window: &str, plugin: &PluginId, id: &str, action: &str) -> Result<()> {
        let holder = self.holder(window, plugin, id).filter(|holder| {
            lock(&self.shown).get(holder).is_some_and(|list| {
                list.iter().any(|n| {
                    &n.plugin == plugin && n.id == id && n.actions.iter().any(|a| a.id == action)
                })
            })
        });
        let Some(holder) = holder else {
            return Err(Error::new("notice.not-found").with("id", id));
        };
        self.remove(&holder, plugin, id);
        self.tell(
            plugin,
            ACTION_EVENT,
            &json!({ "window": window, "id": id, "action": action }),
        );
        Ok(())
    }

    /// The user closed a notice in `window`.
    pub fn dismiss(&self, window: &str, plugin: &PluginId, id: &str) {
        if let Some(holder) = self.holder(window, plugin, id)
            && self.remove(&holder, plugin, id)
        {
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
        if window == EVERYWHERE {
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
