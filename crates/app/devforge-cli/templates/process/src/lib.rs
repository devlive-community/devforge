//! What the plugin does.
//!
//! The IDE may call the plugin several times at once, each call on a thread of its own, so the
//! state lives behind locks. Never hold a lock while asking the IDE (`cx.request`,
//! `cx.call_service`, `cx.fetch`…): debug builds panic when that happens. Work that must not
//! overlap for the same thing takes turns in a `devforge_process_sdk::Serial`.

use devforge_base::{Error, Result};
use devforge_process_sdk::{Cx, Plugin, PluginMutex, UiCaller};
use serde_json::{Value, json};

/// The plugin's state, shared by the calls it takes at the same time.
#[derive(Debug, Default)]
pub struct Backend {
    greeted: PluginMutex<u64>,
}

impl Plugin for Backend {
    /// A call from one of the plugin's UI modules: `sdk.backend.call(method, params)`.
    fn ui_request(&self, cx: &Cx, caller: &UiCaller, method: &str, params: Value) -> Result<Value> {
        match method {
            "greet" => {
                let name = params["name"].as_str().unwrap_or("world").to_string();
                // Counted under the lock, which is let go at once.
                let count = {
                    let mut greeted = self.greeted.lock();
                    *greeted += 1;
                    *greeted
                };
                // A long call checks now and then whether the IDE still wants the answer.
                cx.check()?;
                Ok(json!({
                    "text": format!("Hello, {name}!"),
                    "count": count,
                    "window": caller.window,
                }))
            }
            _ => Err(Error::new("plugin.ui-request.unsupported").with("method", method)),
        }
    }
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
