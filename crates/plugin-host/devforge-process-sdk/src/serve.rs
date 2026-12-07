//! The plugin side: reads the IDE's messages, hands them to a [`Plugin`] and answers.

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};

use devforge_base::{Error, Result};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::framing::{read_frame, write_frame};
use crate::jsonrpc::{RpcError, RpcId, RpcMessage};

/// Where a call from the plugin's UI comes from.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UiCaller {
    /// The window the UI module runs in.
    pub window: String,
    /// The project open in that window.
    #[serde(default)]
    pub project: Option<PathBuf>,
}

/// What a process plugin does. Calls arrive one at a time, in the order the IDE sent them.
pub trait Plugin: Send + 'static {
    fn activate(&mut self, _host: &Host) -> Result<()> {
        Ok(())
    }

    fn deactivate(&mut self, _host: &Host) -> Result<()> {
        Ok(())
    }

    /// Runs a command the plugin contributes.
    fn command(&mut self, _host: &Host, id: &str, _args: Value) -> Result<Value> {
        Err(Error::new("plugin.command.unsupported").with("command", id))
    }

    /// An event of the IDE, such as `platform.window.closed` (`{window}`).
    fn event(&mut self, _host: &Host, _topic: &str, _event: Value) {}

    /// A call from one of the plugin's own UI modules.
    fn ui_request(
        &mut self,
        _host: &Host,
        _caller: &UiCaller,
        method: &str,
        _params: Value,
    ) -> Result<Value> {
        Err(Error::new("plugin.ui-request.unsupported").with("method", method))
    }
}

/// The plugin's way back to the IDE. Cheap to clone and usable from any thread.
#[derive(Clone)]
pub struct Host {
    out: Arc<Mutex<Box<dyn Write + Send>>>,
}

impl std::fmt::Debug for Host {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Host").finish_non_exhaustive()
    }
}

impl Host {
    fn send(&self, message: &RpcMessage) -> Result<()> {
        let mut out = self.out.lock().unwrap_or_else(|p| p.into_inner());
        write_frame(&mut *out, &message.encode())
    }

    /// Sends a notification to the IDE.
    pub fn notify(&self, method: &str, params: Value) -> Result<()> {
        self.send(&RpcMessage::notification(method, params))
    }

    /// Hands `data` under `topic` to the plugin's UI modules in `window`, or in every window.
    pub fn emit(&self, window: Option<&str>, topic: &str, data: Value) -> Result<()> {
        self.notify(
            "ui/emit",
            json!({ "window": window, "topic": topic, "data": data }),
        )
    }
}

#[derive(Deserialize)]
struct CommandParams {
    id: String,
    #[serde(default)]
    args: Value,
}

#[derive(Deserialize)]
struct EventParams {
    topic: String,
    #[serde(default)]
    event: Value,
}

#[derive(Deserialize)]
struct UiParams {
    caller: UiCaller,
    method: String,
    #[serde(default)]
    params: Value,
}

fn parse<T: serde::de::DeserializeOwned>(params: Value) -> Result<T> {
    serde_json::from_value(params)
        .map_err(|e| Error::new("process.rpc.invalid-params").with("reason", e.to_string()))
}

fn not_found(method: &str) -> RpcError {
    RpcError {
        code: RpcError::METHOD_NOT_FOUND,
        message: format!("method not found: {method}"),
        data: None,
    }
}

/// What a request is answered with.
fn answer(
    plugin: &mut dyn Plugin,
    host: &Host,
    method: &str,
    params: Value,
) -> std::result::Result<Value, RpcError> {
    let outcome = match method {
        "initialize" => Ok(json!({})),
        "shutdown" | "plugin/importState" => Ok(Value::Null),
        "plugin/exportState" => Ok(Value::Null),
        "plugin/activate" => plugin.activate(host).map(|()| Value::Null),
        "plugin/deactivate" => plugin.deactivate(host).map(|()| Value::Null),
        "plugin/handleCommand" => {
            parse::<CommandParams>(params).and_then(|p| plugin.command(host, &p.id, p.args))
        }
        "plugin/uiRequest" => parse::<UiParams>(params)
            .and_then(|p| plugin.ui_request(host, &p.caller, &p.method, p.params)),
        _ => return Err(not_found(method)),
    };
    outcome.map_err(|error| RpcError::from_error(&error))
}

enum Work {
    Request {
        id: RpcId,
        method: String,
        params: Value,
    },
    Event {
        topic: String,
        event: Value,
    },
}

/// Serves `plugin` on stdin and stdout until the IDE says `exit` or closes stdin.
pub fn serve(plugin: impl Plugin) -> Result<()> {
    serve_on(BufReader::new(std::io::stdin()), std::io::stdout(), plugin)
}

/// Serves `plugin` on `input` and `output`. Messages are read on the calling thread and handled
/// in order on another, so the plugin may take its time without blocking the reading.
pub fn serve_on(
    mut input: impl BufRead,
    output: impl Write + Send + 'static,
    mut plugin: impl Plugin,
) -> Result<()> {
    let host = Host {
        out: Arc::new(Mutex::new(Box::new(output))),
    };
    let (queue, work) = mpsc::channel::<Work>();
    let worker = {
        let host = host.clone();
        std::thread::Builder::new()
            .name("plugin-worker".into())
            .spawn(move || {
                for item in work {
                    match item {
                        Work::Request { id, method, params } => {
                            let outcome = answer(&mut plugin, &host, &method, params);
                            let reply = RpcMessage::Response {
                                id: Some(id),
                                outcome,
                            };
                            // The IDE went away; reading ends soon.
                            let _ = host.send(&reply);
                        }
                        Work::Event { topic, event } => plugin.event(&host, &topic, event),
                    }
                }
            })
            .map_err(|e| Error::new("process.spawn.failed").with("reason", e.to_string()))?
    };
    let outcome = loop {
        let frame = match read_frame(&mut input) {
            Ok(Some(frame)) => frame,
            Ok(None) => break Ok(()),
            Err(error) => break Err(error),
        };
        let message = match RpcMessage::decode(&frame) {
            Ok(message) => message,
            Err(error) => break Err(error),
        };
        let item = match message {
            RpcMessage::Request { id, method, params } => Work::Request { id, method, params },
            RpcMessage::Notification { method, params } => match method.as_str() {
                "exit" => break Ok(()),
                "plugin/handleEvent" => match parse::<EventParams>(params) {
                    Ok(p) => Work::Event {
                        topic: p.topic,
                        event: p.event,
                    },
                    Err(_) => continue,
                },
                _ => continue,
            },
            // The SDK sends no requests of its own.
            RpcMessage::Response { .. } => continue,
        };
        if queue.send(item).is_err() {
            break Ok(());
        }
    };
    drop(queue);
    let _ = worker.join();
    outcome
}

#[cfg(test)]
#[path = "serve_test.rs"]
mod tests;
