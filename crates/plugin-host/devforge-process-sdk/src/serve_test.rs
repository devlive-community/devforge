use std::io::{Cursor, Write};
use std::sync::{Arc, Mutex};

use devforge_base::{Error, Result};
use serde_json::{Value, json};

use super::{Host, PageRequest, Plugin, UiCaller, serve_on};
use crate::framing::{read_frame, write_frame};
use crate::jsonrpc::{RpcId, RpcMessage};

#[derive(Clone, Default)]
struct Sink(Arc<Mutex<Vec<u8>>>);

impl Write for Sink {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().expect("sink").extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Sink {
    fn messages(&self) -> Vec<RpcMessage> {
        let bytes = self.0.lock().expect("sink").clone();
        let mut reader = Cursor::new(bytes);
        let mut out = Vec::new();
        while let Some(frame) = read_frame(&mut reader).expect("frame") {
            out.push(RpcMessage::decode(&frame).expect("message"));
        }
        out
    }
}

/// Echoes UI calls back as events and remembers what happened.
#[derive(Default)]
struct Echo {
    seen: Arc<Mutex<Vec<String>>>,
}

impl Plugin for Echo {
    fn activate(&mut self, _host: &Host) -> Result<()> {
        self.seen.lock().expect("seen").push("activate".into());
        Ok(())
    }

    fn event(&mut self, _host: &Host, topic: &str, event: Value) {
        self.seen
            .lock()
            .expect("seen")
            .push(format!("{topic} {event}"));
    }

    fn ui_request(
        &mut self,
        host: &Host,
        caller: &UiCaller,
        method: &str,
        params: Value,
    ) -> Result<Value> {
        match method {
            "echo" => {
                host.emit(Some(&caller.window), "echoed", params.clone())?;
                Ok(json!({ "window": caller.window, "params": params }))
            }
            "build" => {
                let task =
                    host.start_task("build", "task.build", json!({ "module": "app" }), true)?;
                task.progress(Some(0.5), Some("task.compile"))?;
                task.log("warn", "deprecated")?;
                task.fail(&Error::new("build.failed").with("errors", 2))?;
                // Dropped without ending: the IDE hears it was abandoned.
                let _left = host.start_task("lint", "task.lint", Value::Null, false)?;
                Ok(Value::Null)
            }
            _ => Err(Error::new("echo.unknown").with("method", method)),
        }
    }

    fn view_page(
        &mut self,
        host: &Host,
        caller: &UiCaller,
        provider: &str,
        request: PageRequest,
    ) -> Result<Value> {
        host.view_changed(provider)?;
        Ok(json!({ "window": caller.window, "parent": request.parent, "limit": request.limit }))
    }
}

fn input(messages: &[RpcMessage]) -> Cursor<Vec<u8>> {
    let mut bytes = Vec::new();
    for message in messages {
        write_frame(&mut bytes, &message.encode()).expect("frame");
    }
    Cursor::new(bytes)
}

#[test]
fn answers_in_order_and_reaches_the_ui() {
    let sink = Sink::default();
    let plugin = Echo::default();
    let seen = Arc::clone(&plugin.seen);
    let caller = json!({ "window": "project-1", "project": "/p" });
    serve_on(
        input(&[
            RpcMessage::request(1, "initialize", json!({})),
            RpcMessage::notification("initialized", json!({})),
            RpcMessage::request(2, "plugin/activate", json!({})),
            RpcMessage::request(
                3,
                "plugin/uiRequest",
                json!({ "caller": caller, "method": "echo", "params": [1] }),
            ),
            RpcMessage::request(
                4,
                "plugin/uiRequest",
                json!({ "caller": caller, "method": "nope" }),
            ),
            RpcMessage::notification(
                "plugin/handleEvent",
                json!({ "topic": "platform.window.closed", "event": { "window": "project-1" } }),
            ),
            RpcMessage::request(5, "plugin/handleCommand", json!({ "id": "x" })),
            RpcMessage::request(6, "something/else", json!({})),
            RpcMessage::notification("exit", Value::Null),
            // Never read.
            RpcMessage::request(7, "plugin/activate", json!({})),
        ]),
        sink.clone(),
        plugin,
    )
    .expect("served");

    assert_eq!(
        *seen.lock().expect("seen"),
        [
            "activate",
            r#"platform.window.closed {"window":"project-1"}"#
        ]
    );
    let messages = sink.messages();
    let ids: Vec<Option<RpcId>> = messages
        .iter()
        .filter_map(|m| match m {
            RpcMessage::Response { id, .. } => Some(id.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        ids,
        (1..=6).map(|n| Some(RpcId::Number(n))).collect::<Vec<_>>()
    );
    // The event went out before the answer.
    assert_eq!(
        messages[2],
        RpcMessage::notification(
            "ui/emit",
            json!({ "window": "project-1", "topic": "echoed", "data": [1] })
        )
    );
    assert_eq!(
        messages[3],
        RpcMessage::response(
            RpcId::Number(3),
            Ok(json!({ "window": "project-1", "params": [1] }))
        )
    );
    let error_code = |index: usize| match &messages[index] {
        RpcMessage::Response {
            outcome: Err(error),
            ..
        } => error.clone().into_error().code().to_string(),
        other => panic!("not an error: {other:?}"),
    };
    assert_eq!(error_code(4), "echo.unknown");
    assert_eq!(error_code(5), "plugin.command.unsupported");
    assert_eq!(error_code(6), "process.rpc.method-not-found");
}

#[test]
fn ends_when_the_ide_closes_stdin() {
    let sink = Sink::default();
    serve_on(input(&[]), sink.clone(), Echo::default()).expect("served");
    assert!(sink.messages().is_empty());
}

#[test]
fn serves_view_pages_and_reloads_views() {
    let sink = Sink::default();
    serve_on(
        input(&[RpcMessage::request(
            1,
            "plugin/viewPage",
            json!({
                "caller": { "window": "w1" },
                "provider": "files",
                "request": { "parent": "/p/src", "query": "" },
            }),
        )]),
        sink.clone(),
        Echo::default(),
    )
    .expect("served");
    assert_eq!(
        sink.messages(),
        [
            RpcMessage::notification("view/changed", json!({ "provider": "files" })),
            RpcMessage::response(
                RpcId::Number(1),
                Ok(json!({ "window": "w1", "parent": "/p/src", "limit": 100 }))
            ),
        ]
    );
}

#[test]
fn reports_background_tasks() {
    let sink = Sink::default();
    serve_on(
        input(&[RpcMessage::request(
            1,
            "plugin/uiRequest",
            json!({ "caller": { "window": "w1" }, "method": "build", "params": null }),
        )]),
        sink.clone(),
        Echo::default(),
    )
    .expect("served");
    assert_eq!(
        sink.messages(),
        [
            RpcMessage::notification(
                "task/start",
                json!({ "key": "build", "title": "task.build", "params": { "module": "app" }, "cancellable": true })
            ),
            RpcMessage::notification(
                "task/progress",
                json!({ "key": "build", "fraction": 0.5, "step": "task.compile" })
            ),
            RpcMessage::notification(
                "task/log",
                json!({ "key": "build", "level": "warn", "text": "deprecated" })
            ),
            RpcMessage::notification(
                "task/end",
                json!({ "key": "build", "error": { "code": "build.failed", "params": { "errors": 2 } } })
            ),
            RpcMessage::notification(
                "task/start",
                json!({ "key": "lint", "title": "task.lint", "params": null, "cancellable": false })
            ),
            RpcMessage::notification(
                "task/end",
                json!({ "key": "lint", "error": { "code": "task.abandoned" } })
            ),
            RpcMessage::response(RpcId::Number(1), Ok(Value::Null)),
        ]
    );
}
