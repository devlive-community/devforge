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
//! `write {id, data}`, `resize {id, cols, rows}`, `close {id}`. Other plugins run a program in a
//! terminal with the service method `open {window, title, program, args?, cwd?}`; the panel
//! then gets the event `opened` (what `create` answers). Errors: `pty.unknown`
//! (`pty`), `pty.spawn-failed` (`program`), `pty.io` (`pty`).

mod plain;
mod shell;
mod terminals;

pub use shell::ShellCommand;
pub use terminals::{SCROLLBACK_BYTES, TerminalInfo, Terminals};

use devforge_base::{Error, Result};
use std::path::Path;
use std::sync::Arc;

use devforge_process_sdk::{Cx, Host, Plugin, PluginMutex, Reply, ServiceCall, UiCaller};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::plain::last_lines;

/// The lines of a terminal `@terminal` brings at most.
const CONTEXT_LINES: usize = 200;
const SHELL_INTEGRATION: &str = "terminal.shellIntegration";

/// The terminal plugin as the IDE runs it.
#[derive(Debug)]
pub struct TerminalPlugin {
    /// Made on first use; dropping them ends every shell.
    terminals: PluginMutex<Option<Arc<Terminals>>>,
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

/// What another plugin has run in a terminal.
#[derive(Debug, Deserialize)]
struct OpenParams {
    window: String,
    title: String,
    program: String,
    #[serde(default)]
    args: Vec<String>,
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
        Self {
            terminals: PluginMutex::new(None),
        }
    }

    fn terminals(&self, host: &Host) -> Arc<Terminals> {
        let mut terminals = self.terminals.lock();
        let made = terminals.get_or_insert_with(|| {
            Arc::new(Terminals::new(ShellCommand::user_default(), host.clone()))
        });
        Arc::clone(made)
    }
}

impl Plugin for TerminalPlugin {
    fn deactivate(&self, _host: &Cx) -> Result<()> {
        // Dropping them ends every shell, once no call uses them.
        *self.terminals.lock() = None;
        Ok(())
    }

    fn event(&self, host: &Cx, topic: &str, event: Value) {
        if topic == "platform.window.closed"
            && let Ok(event) = serde_json::from_value::<WindowEvent>(event)
        {
            self.terminals(host).window_closed(&event.window);
        }
    }

    fn ui_request(
        &self,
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
                let known = host.settings(&[SHELL_INTEGRATION]).unwrap_or_default();
                let scripts = std::env::var_os("DEVFORGE_PLUGIN_DATA")
                    .filter(|_| known.get(SHELL_INTEGRATION) != Some(&Value::Bool(false)))
                    .map(|data| Path::new(&data).join("shell"));
                to_value(terminals.create(window, cwd, p.cols, p.rows, scripts.as_deref())?)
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

    fn call_service(&self, host: &Cx, call: ServiceCall, reply: Reply) {
        let open = |args| {
            let p: OpenParams = params(args)?;
            let command = ShellCommand {
                program: p.program,
                args: p.args,
                env: Vec::new(),
            };
            to_value(
                self.terminals(host)
                    .open(&p.window, &command, p.title, p.cwd)?,
            )
        };
        reply.send(match call.method.as_str() {
            "open" => open(call.args),
            other => Err(Error::new("process.rpc.method-not-found").with("method", other)),
        });
    }

    /// `@terminal` in a question to the AI.
    fn call_extension(
        &self,
        host: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        if (implementation, method) != ("context", "provide") {
            return Err(Error::new("plugin.extension.unsupported")
                .with("implementation", implementation)
                .with("method", method));
        }
        let latest = args["workspace"]
            .as_str()
            .and_then(|project| self.terminals(host).latest(Path::new(project)));
        let (title, text) = latest.map_or_else(
            || ("terminal".into(), String::new()),
            |(title, columns, output)| (title, last_lines(&output, columns, CONTEXT_LINES)),
        );
        let text = if text.is_empty() {
            "(no terminal of the project shows anything)".to_string()
        } else {
            text
        };
        Ok(json!([{ "kind": "terminal", "title": title, "text": text }]))
    }
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
