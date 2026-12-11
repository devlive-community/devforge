//! The project view plugin's code: the files of the project a window shows, one folder level
//! at a time, for the plugin's tree view (provider `files`).
//!
//! While a window's view shows a project, the project is watched; when its files change the
//! view loads again. Closing the window, or stopping the plugin, stops the watching. Errors:
//! `files.no-project` (`window`), `files.unreadable` (`path`, `reason`), `view.item.unknown`
//! (`item`).

mod files;
mod watch;

pub use files::{HIDDEN, list};
pub use watch::Watches;

use devforge_base::{Error, Result};
use devforge_process_sdk::{Cx, Host, PageRequest, SerialPlugin, UiCaller};
use serde::Deserialize;
use serde_json::Value;

/// The provider name the plugin's view uses.
pub const FILES: &str = "files";

/// The project view plugin as the IDE runs it.
#[derive(Debug, Default)]
pub struct ProjectViewPlugin {
    watches: Option<Watches>,
}

#[derive(Debug, Deserialize)]
struct WindowEvent {
    window: String,
}

impl ProjectViewPlugin {
    pub fn new() -> Self {
        Self::default()
    }

    fn watches(&mut self, host: &Host) -> &Watches {
        self.watches.get_or_insert_with(|| {
            let host = host.clone();
            Watches::new(move || {
                // The IDE went away; the process ends soon.
                let _ = host.view_changed(FILES);
            })
        })
    }
}

impl SerialPlugin for ProjectViewPlugin {
    fn deactivate(&mut self, _host: &Cx) -> Result<()> {
        self.watches = None;
        Ok(())
    }

    fn event(&mut self, host: &Cx, topic: &str, event: Value) {
        if topic == "platform.window.closed"
            && let Ok(event) = serde_json::from_value::<WindowEvent>(event)
        {
            self.watches(host).window_closed(&event.window);
        }
    }

    fn view_page(
        &mut self,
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
        )?;
        Ok(serde_json::json!({ "items": page.items, "total": page.total }))
    }
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
