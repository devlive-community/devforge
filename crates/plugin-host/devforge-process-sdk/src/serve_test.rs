use std::io::{Cursor, Write};
use std::sync::{Arc, Mutex};

use devforge_base::{Error, Result};
use serde_json::{Value, json};

use super::{Cx, PageRequest, Plugin, Reply, ServiceCall, UiCaller, serve_lanes, serve_serial_on};
use crate::framing::{read_frame, write_frame};
use crate::jsonrpc::{RpcId, RpcMessage};
use crate::pool::Lanes;
use crate::serial::{Locked, SerialPlugin};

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

impl SerialPlugin for Echo {
    fn activate(&mut self, _cx: &Cx) -> Result<()> {
        self.seen.lock().expect("seen").push("activate".into());
        Ok(())
    }

    fn event(&mut self, _cx: &Cx, topic: &str, event: Value) {
        self.seen
            .lock()
            .expect("seen")
            .push(format!("{topic} {event}"));
    }

    fn ui_request(
        &mut self,
        host: &Cx,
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
        host: &Cx,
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
    serve_serial_on(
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
    serve_serial_on(input(&[]), sink.clone(), Echo::default()).expect("served");
    assert!(sink.messages().is_empty());
}

#[test]
fn serves_view_pages_and_reloads_views() {
    let sink = Sink::default();
    serve_serial_on(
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
    serve_serial_on(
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
                json!({ "key": "build", "title": "task.build", "params": { "module": "app" }, "cancellable": true, "retryable": false })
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
                json!({ "key": "lint", "title": "task.lint", "params": null, "cancellable": false, "retryable": false })
            ),
            RpcMessage::notification(
                "task/end",
                json!({ "key": "lint", "error": { "code": "task.abandoned" } })
            ),
            RpcMessage::response(RpcId::Number(1), Ok(Value::Null)),
        ]
    );
}

/// Asks the IDE while answering a UI call, and serves its extension.
struct Asker;

impl SerialPlugin for Asker {
    fn ui_request(
        &mut self,
        host: &Cx,
        _caller: &UiCaller,
        method: &str,
        params: Value,
    ) -> Result<Value> {
        match method {
            "ask" => host.request("ide/echo", params),
            "list" => Ok(serde_json::to_value(
                host.extensions("p.point")?
                    .into_iter()
                    .map(|c| c.plugin)
                    .collect::<Vec<_>>(),
            )
            .expect("json")),
            "short" => {
                host.request_within(std::time::Duration::from_millis(50), "ide/slow", params)
            }
            _ => Err(Error::new("nope")),
        }
    }

    fn call_extension(
        &mut self,
        _cx: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        Ok(json!({ "implementation": implementation, "method": method, "args": args }))
    }
}

/// The IDE's end of a plugin served on pipes.
pub(crate) struct Ide {
    to_plugin: std::io::PipeWriter,
    from_plugin: std::io::BufReader<std::io::PipeReader>,
    served: std::thread::JoinHandle<Result<()>>,
}

impl Ide {
    fn start(plugin: impl SerialPlugin) -> Self {
        Self::shared(Arc::new(Locked::new(plugin)), Lanes::SERIAL)
    }

    /// Serves `plugin` with its work spread over `lanes`.
    pub(crate) fn shared(plugin: Arc<dyn Plugin>, lanes: Lanes) -> Self {
        let (input, to_plugin) = std::io::pipe().expect("pipe");
        let (from_plugin, output) = std::io::pipe().expect("pipe");
        let served = std::thread::spawn(move || {
            serve_lanes(std::io::BufReader::new(input), output, plugin, lanes)
        });
        Self {
            to_plugin,
            from_plugin: std::io::BufReader::new(from_plugin),
            served,
        }
    }

    pub(crate) fn send(&mut self, message: &RpcMessage) {
        write_frame(&mut self.to_plugin, &message.encode()).expect("send");
    }

    pub(crate) fn next(&mut self) -> RpcMessage {
        let frame = read_frame(&mut self.from_plugin)
            .expect("read")
            .expect("a message");
        RpcMessage::decode(&frame).expect("message")
    }

    pub(crate) fn ui(&mut self, id: i64, method: &str, params: Value) {
        self.send(&RpcMessage::request(
            id,
            "plugin/uiRequest",
            json!({ "caller": { "window": "w" }, "method": method, "params": params }),
        ));
    }

    pub(crate) fn finish(self) {
        drop(self.to_plugin);
        self.served.join().expect("join").expect("served");
    }
}

#[test]
fn the_plugin_asks_the_ide_and_gets_the_answer() {
    let mut ide = Ide::start(Asker);
    ide.ui(1, "ask", json!({ "n": 7 }));
    let RpcMessage::Request { id, method, params } = ide.next() else {
        panic!("expected the plugin's request");
    };
    assert_eq!(method, "ide/echo");
    assert_eq!(params, json!({ "n": 7 }));
    ide.send(&RpcMessage::response(id, Ok(json!({ "echoed": 7 }))));
    let RpcMessage::Response { id, outcome } = ide.next() else {
        panic!("expected the answer");
    };
    assert_eq!(id, Some(RpcId::Number(1)));
    assert_eq!(outcome.expect("ok"), json!({ "echoed": 7 }));

    // The IDE's errors come back as the plugin's errors, with their code.
    ide.ui(2, "ask", json!({}));
    let RpcMessage::Request { id, .. } = ide.next() else {
        panic!("expected the plugin's request");
    };
    ide.send(&RpcMessage::response(id, Err(Error::new("ide.refused"))));
    let RpcMessage::Response { outcome, .. } = ide.next() else {
        panic!("expected the answer");
    };
    assert_eq!(
        outcome.expect_err("refused").into_error().code(),
        "ide.refused"
    );
    ide.finish();
}

#[test]
fn extensions_are_listed_and_called() {
    let mut ide = Ide::start(Asker);
    ide.ui(1, "list", json!({}));
    let RpcMessage::Request { id, method, params } = ide.next() else {
        panic!("expected the plugin's request");
    };
    assert_eq!(method, "extensions/list");
    assert_eq!(params, json!({ "point": "p.point" }));
    let listed = json!([{ "plugin": "a.b.c", "id": "x", "callable": true, "data": {} }]);
    ide.send(&RpcMessage::response(id, Ok(listed)));
    let RpcMessage::Response { outcome, .. } = ide.next() else {
        panic!("expected the answer");
    };
    assert_eq!(outcome.expect("ok"), json!(["a.b.c"]));

    ide.send(&RpcMessage::request(
        2,
        "plugin/callExtension",
        json!({ "implementation": "jdk", "method": "detect", "args": { "deep": true } }),
    ));
    let RpcMessage::Response { outcome, .. } = ide.next() else {
        panic!("expected the answer");
    };
    assert_eq!(
        outcome.expect("ok"),
        json!({ "implementation": "jdk", "method": "detect", "args": { "deep": true } })
    );
    ide.finish();
}

#[test]
fn an_unanswered_request_times_out() {
    let mut ide = Ide::start(Asker);
    ide.ui(1, "short", json!({}));
    let RpcMessage::Request { id, .. } = ide.next() else {
        panic!("expected the plugin's request");
    };
    let RpcMessage::Response { outcome, .. } = ide.next() else {
        panic!("expected the answer");
    };
    let error = outcome.expect_err("timed out").into_error();
    assert_eq!(error.code(), "process.request.timeout");
    // A late answer is dropped quietly.
    ide.send(&RpcMessage::response(id, Ok(json!(null))));
    ide.finish();
}

/// Fetches through the IDE when its UI asks.
struct Fetcher;

impl SerialPlugin for Fetcher {
    fn ui_request(
        &mut self,
        host: &Cx,
        _caller: &UiCaller,
        _method: &str,
        params: Value,
    ) -> Result<Value> {
        let url = params["url"].as_str().unwrap_or_default();
        let read = host.fetch(url, Some(10))?;
        Ok(json!({ "status": read.status, "text": read.text }))
    }
}

#[test]
fn fetching_asks_the_ide() {
    let mut ide = Ide::start(Fetcher);
    ide.ui(1, "get", json!({ "url": "https://example.com/a" }));
    let RpcMessage::Request { id, method, params } = ide.next() else {
        panic!("expected the plugin's request");
    };
    assert_eq!(method, "net/fetch");
    assert_eq!(
        params,
        json!({ "url": "https://example.com/a", "maxBytes": 10 })
    );
    ide.send(&RpcMessage::response(
        id,
        Ok(json!({ "status": 200, "contentType": "text/plain", "text": "hi" })),
    ));
    let RpcMessage::Response { outcome, .. } = ide.next() else {
        panic!("expected the answer");
    };
    assert_eq!(outcome.expect("ok"), json!({ "status": 200, "text": "hi" }));
    ide.finish();
}

/// Sends a request through the IDE when its UI asks.
struct Sender;

impl SerialPlugin for Sender {
    fn ui_request(
        &mut self,
        host: &Cx,
        _caller: &UiCaller,
        _method: &str,
        _params: Value,
    ) -> Result<Value> {
        let request = crate::SendRequest {
            method: "DELETE".into(),
            url: "https://example.com/a/1".into(),
            headers: vec![("Accept".into(), "*/*".into())],
            ..Default::default()
        };
        let sent = host.http(&request)?;
        Ok(json!({ "status": sent.status, "reason": sent.reason }))
    }
}

#[test]
fn requests_are_sent_through_the_ide() {
    let mut ide = Ide::start(Sender);
    ide.ui(1, "go", json!({}));
    let RpcMessage::Request { id, method, params } = ide.next() else {
        panic!("expected the plugin's request");
    };
    assert_eq!(method, "net/request");
    assert_eq!(
        params,
        json!({ "method": "DELETE", "url": "https://example.com/a/1", "headers": [["Accept", "*/*"]] })
    );
    ide.send(&RpcMessage::response(
        id,
        Ok(json!({ "status": 404, "reason": "Not Found", "headers": [], "body": "" })),
    ));
    let RpcMessage::Response { outcome, .. } = ide.next() else {
        panic!("expected the answer");
    };
    assert_eq!(
        outcome.expect("ok"),
        json!({ "status": 404, "reason": "Not Found" })
    );
    ide.finish();
}

/// Reads its setting `sample.mode` and stores what its UI asks.
struct Configured;

impl SerialPlugin for Configured {
    fn ui_request(
        &mut self,
        host: &Cx,
        _caller: &UiCaller,
        _method: &str,
        params: Value,
    ) -> Result<Value> {
        host.set_setting("sample.mode", params["mode"].clone())?;
        Ok(host.setting("sample.mode")?.unwrap_or(Value::Null))
    }
}

#[test]
fn settings_are_asked_of_the_ide() {
    let mut ide = Ide::start(Configured);
    ide.ui(1, "set", json!({ "mode": "b" }));
    let RpcMessage::Request { id, method, params } = ide.next() else {
        panic!("expected the plugin's request");
    };
    assert_eq!(method, "settings/set");
    assert_eq!(params, json!({ "key": "sample.mode", "value": "b" }));
    ide.send(&RpcMessage::response(id, Ok(Value::Null)));
    let RpcMessage::Request { id, method, params } = ide.next() else {
        panic!("expected the plugin's request");
    };
    assert_eq!(method, "settings/get");
    assert_eq!(params, json!({ "keys": ["sample.mode"] }));
    ide.send(&RpcMessage::response(id, Ok(json!({ "sample.mode": "b" }))));
    let RpcMessage::Response { outcome, .. } = ide.next() else {
        panic!("expected the answer");
    };
    assert_eq!(outcome.expect("ok"), json!("b"));
    ide.finish();
}

/// Answers `slow` from another thread once `go` arrives, `fast` at once, drops `never`
/// unanswered, and calls a service of a dependency for its UI.
#[derive(Default)]
struct Servicer {
    go: Option<std::sync::mpsc::Sender<()>>,
}

impl SerialPlugin for Servicer {
    fn ui_request(
        &mut self,
        host: &Cx,
        _caller: &UiCaller,
        method: &str,
        params: Value,
    ) -> Result<Value> {
        match method {
            "go" => {
                if let Some(go) = self.go.take() {
                    let _ = go.send(());
                }
                Ok(Value::Null)
            }
            "use" => host.call_service(
                "devforge:sample/echo@1",
                "echo",
                params,
                std::time::Duration::from_secs(90),
            ),
            _ => Err(Error::new("nope")),
        }
    }

    fn call_service(&mut self, _cx: &Cx, call: ServiceCall, reply: Reply) {
        match call.method.as_str() {
            "slow" => {
                let (go, wait) = std::sync::mpsc::channel();
                self.go = Some(go);
                std::thread::spawn(move || {
                    let _ = wait.recv();
                    reply.send(Ok(json!({ "late": true })));
                });
            }
            "fast" => reply.send(Ok(json!({
                "caller": call.caller.plugin,
                "dir": call.caller.dir,
                "args": call.args,
            }))),
            _ => drop(reply),
        }
    }
}

fn service(id: i64, method: &str) -> RpcMessage {
    RpcMessage::request(
        id,
        "plugin/callService",
        json!({
            "implementation": "svc",
            "method": method,
            "args": { "n": 1 },
            "caller": { "plugin": "a.b.c", "dir": "/plugins/a.b.c" },
        }),
    )
}

#[test]
fn services_answer_later_without_blocking_the_plugin() {
    let mut ide = Ide::start(Servicer::default());
    ide.send(&service(1, "slow"));
    // The slow call does not hold up the next ones.
    ide.send(&service(2, "fast"));
    let RpcMessage::Response { id, outcome } = ide.next() else {
        panic!("expected the fast answer");
    };
    assert_eq!(id, Some(RpcId::Number(2)));
    assert_eq!(
        outcome.expect("ok"),
        json!({ "caller": "a.b.c", "dir": "/plugins/a.b.c", "args": { "n": 1 } })
    );
    ide.send(&service(3, "never"));
    let RpcMessage::Response { id, outcome } = ide.next() else {
        panic!("expected the dropped answer");
    };
    assert_eq!(id, Some(RpcId::Number(3)));
    assert_eq!(
        outcome.expect_err("dropped").into_error().code(),
        "plugin.service.unanswered"
    );
    ide.ui(4, "go", json!({}));
    let mut answers = vec![ide.next(), ide.next()];
    answers.sort_by_key(|message| match message {
        RpcMessage::Response {
            id: Some(RpcId::Number(id)),
            ..
        } => *id,
        _ => 0,
    });
    assert_eq!(
        answers,
        vec![
            RpcMessage::response(RpcId::Number(1), Ok(json!({ "late": true }))),
            RpcMessage::response(RpcId::Number(4), Ok(Value::Null)),
        ]
    );
    ide.finish();
}

#[test]
fn services_of_dependencies_are_called_through_the_ide() {
    let mut ide = Ide::start(Servicer::default());
    ide.ui(1, "use", json!({ "text": "hi" }));
    let RpcMessage::Request { id, method, params } = ide.next() else {
        panic!("expected the plugin's request");
    };
    assert_eq!(method, "services/call");
    assert_eq!(
        params,
        json!({
            "interface": "devforge:sample/echo@1",
            "method": "echo",
            "args": { "text": "hi" },
            "timeoutMs": 90_000,
        })
    );
    ide.send(&RpcMessage::response(id, Ok(json!("hi"))));
    let RpcMessage::Response { outcome, .. } = ide.next() else {
        panic!("expected the answer");
    };
    assert_eq!(outcome.expect("ok"), json!("hi"));
    ide.finish();
}

/// Waits until the IDE cancels the call, then tries to ask the IDE; counts the calls it runs.
#[derive(Default)]
struct Patient {
    ran: Arc<Mutex<Vec<String>>>,
}

impl SerialPlugin for Patient {
    fn ui_request(
        &mut self,
        cx: &Cx,
        _caller: &UiCaller,
        method: &str,
        _params: Value,
    ) -> Result<Value> {
        self.ran.lock().expect("ran").push(method.to_string());
        if method != "wait" {
            return Ok(Value::Null);
        }
        cx.emit(None, "waiting", json!(cx.id()))?;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !cx.cancelled() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let asked = cx
            .request("never/asked", Value::Null)
            .expect_err("cancelled");
        Ok(json!({
            "cancelled": cx.cancelled(),
            "check": cx.check().expect_err("cancelled").code(),
            "asked": asked.code(),
        }))
    }

    fn call_service(&mut self, cx: &Cx, _call: ServiceCall, reply: Reply) {
        let _ = cx.emit(None, "waiting", json!(cx.id()));
        std::thread::spawn(move || {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while !reply.cancelled() && std::time::Instant::now() < deadline {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            let cancelled = reply.cancelled();
            reply.send(Ok(json!({ "cancelled": cancelled })));
        });
    }
}

fn cancel(id: i64) -> RpcMessage {
    RpcMessage::notification("$/cancelRequest", json!({ "id": id }))
}

#[test]
fn cancelled_requests_stop_or_never_start() {
    let plugin = Patient::default();
    let ran = Arc::clone(&plugin.ran);
    let mut ide = Ide::start(plugin);
    ide.ui(1, "wait", json!({}));
    let RpcMessage::Notification { method, params } = ide.next() else {
        panic!("expected the plugin to say it waits");
    };
    assert_eq!(method, "ui/emit");
    assert_eq!(params["data"], json!(1));
    // Queued behind the waiting call, then cancelled before it starts.
    ide.ui(2, "count", json!({}));
    ide.send(&cancel(2));
    // An id the plugin does not know changes nothing.
    ide.send(&cancel(99));
    ide.send(&cancel(1));
    let RpcMessage::Response { id, outcome } = ide.next() else {
        panic!("expected the waiting call's answer");
    };
    assert_eq!(id, Some(RpcId::Number(1)));
    assert_eq!(
        outcome.expect("answered"),
        json!({ "cancelled": true, "check": "cancelled", "asked": "cancelled" })
    );
    let RpcMessage::Response { id, outcome } = ide.next() else {
        panic!("expected the cancelled call's answer");
    };
    assert_eq!(id, Some(RpcId::Number(2)));
    let error = outcome.expect_err("cancelled");
    assert_eq!(error.code, crate::RpcError::CANCELLED);
    assert!(error.into_error().is_cancelled());
    // Calls after it run as before.
    ide.ui(3, "count", json!({}));
    assert_eq!(
        ide.next(),
        RpcMessage::response(RpcId::Number(3), Ok(Value::Null))
    );
    ide.finish();
    assert_eq!(*ran.lock().expect("ran"), vec!["wait", "count"]);
}

#[test]
fn a_service_hears_that_its_caller_gave_up() {
    let mut ide = Ide::start(Patient::default());
    ide.send(&service(1, "slow"));
    assert!(matches!(ide.next(), RpcMessage::Notification { .. }));
    ide.send(&cancel(1));
    assert_eq!(
        ide.next(),
        RpcMessage::response(RpcId::Number(1), Ok(json!({ "cancelled": true })))
    );
    ide.finish();
}

/// Panics when asked to, in a call, a service or an event.
struct Brittle;

impl SerialPlugin for Brittle {
    fn event(&mut self, cx: &Cx, topic: &str, _event: Value) {
        if topic == "boom" {
            panic!("the event broke");
        }
        let _ = cx.emit(None, "event", json!(topic));
    }

    fn ui_request(
        &mut self,
        _cx: &Cx,
        _caller: &UiCaller,
        method: &str,
        _params: Value,
    ) -> Result<Value> {
        if method == "boom" {
            panic!("the call broke");
        }
        Ok(json!(method))
    }

    fn call_service(&mut self, _cx: &Cx, call: ServiceCall, reply: Reply) {
        if call.method == "later" {
            std::thread::spawn(move || {
                let _reply = reply;
                panic!("the service's thread broke");
            });
            return;
        }
        let _reply = reply;
        panic!("the service broke");
    }
}

fn event(topic: &str) -> RpcMessage {
    RpcMessage::notification("plugin/handleEvent", json!({ "topic": topic, "event": {} }))
}

#[test]
fn a_panic_fails_only_its_own_call() {
    let mut ide = Ide::start(Brittle);
    ide.ui(1, "boom", json!({}));
    let RpcMessage::Response { id, outcome } = ide.next() else {
        panic!("expected the broken call's answer");
    };
    assert_eq!(id, Some(RpcId::Number(1)));
    let error = outcome.expect_err("panicked").into_error();
    assert_eq!(error.code(), "plugin.panicked");
    assert_eq!(
        error.params().get("message"),
        Some(&"the call broke".into())
    );
    ide.send(&event("boom"));
    ide.send(&event("after"));
    assert!(
        matches!(ide.next(), RpcMessage::Notification { params, .. } if params["data"] == "after")
    );
    for (id, method) in [(2, "now"), (3, "later")] {
        ide.send(&service(id, method));
        let RpcMessage::Response { outcome, .. } = ide.next() else {
            panic!("expected the broken service's answer");
        };
        let error = outcome.expect_err("panicked").into_error();
        assert_eq!(error.code(), "plugin.panicked");
        assert_eq!(error.params().get("method"), Some(&method.into()));
    }
    ide.ui(4, "fine", json!({}));
    assert_eq!(
        ide.next(),
        RpcMessage::response(RpcId::Number(4), Ok(json!("fine")))
    );
    ide.finish();
}

/// Streams through the IDE when its UI asks, stopping after `stop` pieces when given.
struct Streamer;

impl SerialPlugin for Streamer {
    fn ui_request(
        &mut self,
        host: &Cx,
        _caller: &UiCaller,
        _method: &str,
        params: Value,
    ) -> Result<Value> {
        let stop = params["stop"].as_u64();
        let mut seen = Vec::new();
        let end = host.stream(
            &crate::StreamRequest {
                method: "POST".into(),
                url: "https://api.example.com/v1/messages".into(),
                body: Some("{}".into()),
                sse: true,
                ..Default::default()
            },
            |part| {
                seen.push(match part {
                    crate::StreamPart::Head { status, .. } => format!("head {status}"),
                    crate::StreamPart::Data(text) => format!("data {text}"),
                    crate::StreamPart::Event { event, data, .. } => format!("{event} {data}"),
                });
                stop.is_none_or(|stop| (seen.len() as u64) < stop)
            },
        )?;
        Ok(json!({ "seen": seen, "cancelled": end.cancelled }))
    }
}

fn streamed(stream: &str, piece: Value) -> RpcMessage {
    let mut event = piece;
    event["stream"] = json!(stream);
    RpcMessage::notification(
        "plugin/handleEvent",
        json!({ "topic": "net/streamed", "event": event }),
    )
}

#[test]
fn streams_hand_their_pieces_on_in_order() {
    let mut ide = Ide::start(Streamer);
    ide.ui(1, "go", json!({}));
    let RpcMessage::Request { id, method, params } = ide.next() else {
        panic!("expected the plugin's request");
    };
    assert_eq!(method, "net/stream");
    assert_eq!(params["sse"], json!(true));
    let stream = params["stream"].as_str().expect("name").to_string();
    ide.send(&streamed(
        &stream,
        json!({ "head": { "status": 200, "reason": "OK", "headers": [] } }),
    ));
    for n in 0..5 {
        ide.send(&streamed(
            &stream,
            json!({ "event": { "event": "delta", "data": n.to_string() } }),
        ));
    }
    ide.send(&streamed("someone-else", json!({ "data": "not mine" })));
    ide.send(&RpcMessage::response(
        id,
        Ok(json!({ "bytes": 10, "millis": 3, "cancelled": false })),
    ));
    let RpcMessage::Response { outcome, .. } = ide.next() else {
        panic!("expected the answer");
    };
    assert_eq!(
        outcome.expect("ok"),
        json!({
            "seen": ["head 200", "delta 0", "delta 1", "delta 2", "delta 3", "delta 4"],
            "cancelled": false,
        })
    );
    ide.finish();
}

#[test]
fn a_plugin_stops_a_stream_by_returning_false() {
    let mut ide = Ide::start(Streamer);
    ide.ui(1, "go", json!({ "stop": 2 }));
    let RpcMessage::Request { id, params, .. } = ide.next() else {
        panic!("expected the plugin's request");
    };
    let stream = params["stream"].as_str().expect("name").to_string();
    ide.send(&streamed(
        &stream,
        json!({ "head": { "status": 200, "reason": "OK", "headers": [] } }),
    ));
    ide.send(&streamed(&stream, json!({ "data": "a" })));
    let RpcMessage::Notification { method, params } = ide.next() else {
        panic!("expected the cancel");
    };
    assert_eq!(method, "net/cancel");
    assert_eq!(params, json!({ "stream": stream }));
    ide.send(&streamed(&stream, json!({ "data": "late" })));
    ide.send(&RpcMessage::response(
        id,
        Ok(json!({ "bytes": 2, "millis": 1, "cancelled": true })),
    ));
    let RpcMessage::Response { outcome, .. } = ide.next() else {
        panic!("expected the answer");
    };
    assert_eq!(
        outcome.expect("ok"),
        json!({ "seen": ["head 200", "data a"], "cancelled": true })
    );
    ide.finish();
}
