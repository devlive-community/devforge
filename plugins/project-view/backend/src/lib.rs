//! The project view plugin's code: the files of the project a window shows, one folder level
//! at a time, for the plugin's tree view (provider `files`).
//!
//! While a window's view shows a project, the project is watched; when its files change the
//! view loads again. Closing the window, or stopping the plugin, stops the watching. Errors:
//! `files.no-project` (`window`), `files.unreadable` (`path`, `reason`), `view.item.unknown`
//! (`item`).

mod files;
mod watch;

pub use files::{HIDDEN, Options, SortBy, list};
pub use watch::Watches;

use devforge_base::{Error, Result};
use std::sync::Arc;

use devforge_process_sdk::{
    Cx, Host, PageRequest, Plugin, PluginMutex, SETTINGS_CHANGED, UiCaller,
};
use serde::Deserialize;
use serde_json::Value;

/// The provider name the plugin's view uses.
pub const FILES: &str = "files";

/// The project view plugin as the IDE runs it.
#[derive(Debug, Default)]
pub struct ProjectViewPlugin {
    /// Made on first use; dropped when the plugin is deactivated.
    watches: PluginMutex<Option<Arc<Watches>>>,
    /// What the settings said last, until they change.
    options: PluginMutex<Option<Options>>,
}

#[derive(Debug, Deserialize)]
struct WindowEvent {
    window: String,
}

impl ProjectViewPlugin {
    pub fn new() -> Self {
        Self::default()
    }

    fn options(&self, host: &Host) -> Options {
        if let Some(options) = self.options.lock().clone() {
            return options;
        }
        let Ok(values) = host.settings(&[]) else {
            return Options::default();
        };
        let options = Options::read(&values);
        *self.options.lock() = Some(options.clone());
        options
    }

    fn watches(&self, host: &Host) -> Arc<Watches> {
        let mut watches = self.watches.lock();
        let made = watches.get_or_insert_with(|| {
            let host = host.clone();
            Arc::new(Watches::new(move || {
                // The IDE went away; the process ends soon.
                let _ = host.view_changed(FILES);
            }))
        });
        Arc::clone(made)
    }
}

impl Plugin for ProjectViewPlugin {
    fn deactivate(&self, _host: &Cx) -> Result<()> {
        *self.watches.lock() = None;
        Ok(())
    }

    fn event(&self, host: &Cx, topic: &str, event: Value) {
        if topic == SETTINGS_CHANGED {
            *self.options.lock() = None;
            // The IDE went away; the process ends soon.
            let _ = host.view_changed(FILES);
            return;
        }
        if topic == "platform.window.closed"
            && let Ok(event) = serde_json::from_value::<WindowEvent>(event)
        {
            self.watches(host).window_closed(&event.window);
        }
    }

    fn view_page(
        &self,
        host: &Cx,
        caller: &UiCaller,
        provider: &str,
        request: PageRequest,
    ) -> Result<Value> {
        if provider != FILES {
            return Err(Error::new("plugin.view-provider.unsupported").with("provider", provider));
        }
        let root = caller
            .project
            .clone()
            .ok_or_else(|| Error::new("files.no-project").with("window", caller.window.as_str()))?;
        self.watches(host).watch(&caller.window, &root);
        let page = list(
            &root,
            request.parent.as_deref(),
            &request.query,
            request.offset,
            request.limit,
            &self.options(host),
            // Shown when the IDE cannot say.
            &|folders| host.left_out(&root, folders).unwrap_or_default(),
        )?;
        Ok(serde_json::json!({ "items": page.items, "total": page.total }))
    }
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
