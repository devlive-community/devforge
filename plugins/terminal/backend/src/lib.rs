//! The terminal plugin's code: the user's shell in pseudo terminals, for the panel.
//!
//! Each terminal belongs to the window that started it. Its output is sent to the panel of
//! that window as `output` events (`{id, offset, data}`, data in base64, offset counting the
//! bytes produced before it) and kept in a bounded scrollback, so a panel that shows the
//! terminal again replays it (`replay`) and then follows the events from where the replay
//! ended. When the shell ends, an `exit` event (`{id, code}`) follows. Closing a terminal or
//! its window ends its shell; so does stopping the plugin.
//!
//! Calls from the panel: `create {cols?, rows?, cwd?}`, `list`, `replay {id}`,
//! `write {id, data}`, `resize {id, cols, rows}`, `close {id}`. Errors: `pty.unknown`
//! (`pty`), `pty.spawn-failed` (`program`), `pty.io` (`pty`).

mod shell;
mod terminals;

pub use shell::ShellCommand;
pub use terminals::{SCROLLBACK_BYTES, TerminalInfo, Terminals};

use devforge_base::{Error, Result};
use devforge_process_sdk::{Cx, Host, SerialPlugin, UiCaller};
use serde::Deserialize;
use serde_json::{Value, json};

/// The terminal plugin as the IDE runs it.
#[derive(Debug)]
pub struct TerminalPlugin {
    terminals: Option<Terminals>,
}

impl Default for TerminalPlugin {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateParams {
    #[serde(default = "default_cols")]
    cols: u16,
    #[serde(default = "default_rows")]
    rows: u16,
    #[serde(default)]
    cwd: Option<std::path::PathBuf>,
}

fn default_cols() -> u16 {
    80
}

fn default_rows() -> u16 {
    24
}

#[derive(Debug, Deserialize)]
struct IdParams {
    id: u64,
}

#[derive(Debug, Deserialize)]
struct WriteParams {
    id: u64,
    data: String,
}

#[derive(Debug, Deserialize)]
struct ResizeParams {
    id: u64,
    cols: u16,
    rows: u16,
}

#[derive(Debug, Deserialize)]
struct WindowEvent {
    window: String,
}

/// A call's parameters; none at all reads as `{}`, so calls that need none may omit them.
fn params<T: serde::de::DeserializeOwned>(value: Value) -> Result<T> {
    let value = if value.is_null() { json!({}) } else { value };
    serde_json::from_value(value)
        .map_err(|e| Error::new("process.rpc.invalid-params").with("reason", e.to_string()))
}

fn to_value(value: impl serde::Serialize) -> Result<Value> {
    serde_json::to_value(value)
        .map_err(|e| Error::new("process.rpc.invalid-result").with("reason", e.to_string()))
}

impl TerminalPlugin {
    pub fn new() -> Self {
        Self { terminals: None }
    }

    fn terminals(&mut self, host: &Host) -> &Terminals {
        self.terminals
            .get_or_insert_with(|| Terminals::new(ShellCommand::user_default(), host.clone()))
    }
}

impl SerialPlugin for TerminalPlugin {
    fn deactivate(&mut self, _host: &Cx) -> Result<()> {
        // Dropping them ends every shell.
        self.terminals = None;
        Ok(())
    }

    fn event(&mut self, host: &Cx, topic: &str, event: Value) {
        if topic == "platform.window.closed"
            && let Ok(event) = serde_json::from_value::<WindowEvent>(event)
        {
            self.terminals(host).window_closed(&event.window);
        }
    }

    fn ui_request(
        &mut self,
        host: &Cx,
        caller: &UiCaller,
        method: &str,
        value: Value,
    ) -> Result<Value> {
        let terminals = self.terminals(host);
        let window = caller.window.as_str();
        match method {
            "create" => {
                let p: CreateParams = params(value)?;
                let cwd = p.cwd.or_else(|| caller.project.clone());
                to_value(terminals.create(window, cwd, p.cols, p.rows)?)
            }
            "list" => to_value(terminals.list(window)),
            "replay" => {
                let p: IdParams = params(value)?;
                let replay = terminals.replay(window, p.id)?;
                Ok(json!({
                    "data": replay.data,
                    "offset": replay.offset,
                    "exitCode": replay.exit_code,
                }))
            }
            "write" => {
                let p: WriteParams = params(value)?;
                terminals.write(window, p.id, &p.data)?;
                Ok(Value::Null)
            }
            "resize" => {
                let p: ResizeParams = params(value)?;
                terminals.resize(window, p.id, p.cols, p.rows)?;
                Ok(Value::Null)
            }
            "close" => {
                let p: IdParams = params(value)?;
                terminals.close(window, p.id)?;
                Ok(Value::Null)
            }
            _ => Err(Error::new("plugin.ui-request.unsupported").with("method", method)),
        }
    }
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
