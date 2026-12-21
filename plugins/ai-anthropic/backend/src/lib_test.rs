use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use devforge_ai::{Accumulator, Delta, Message, Options, Request, StopReason};
use devforge_base::{Error, Result};
use devforge_process_sdk::{StreamEnd, StreamPart, StreamRequest};
use serde_json::{Value, json};

use super::{AnthropicPlugin, Endpoint, StreamArgs};
use crate::transport::Net;

/// Answers every request with one scripted answer, and keeps what was asked.
struct Scripted {
    status: u16,
    body: Vec<String>,
    fail: Option<Error>,
    /// Keeps the answer open until the reader stops.
    hold: bool,
    seen: Mutex<Vec<StreamRequest>>,
    stopped: AtomicBool,
}

impl Scripted {
    fn new(status: u16, body: Vec<String>) -> Arc<Self> {
        Arc::new(Self {
            status,
            body,
            fail: None,
            hold: false,
            seen: Mutex::new(Vec::new()),
            stopped: AtomicBool::new(false),
        })
    }
}

impl Net for Scripted {
    fn stream(
        &self,
        request: &StreamRequest,
        each: &mut dyn FnMut(StreamPart) -> bool,
    ) -> Result<StreamEnd> {
        self.seen.lock().expect("seen").push(request.clone());
        if let Some(error) = &self.fail {
            return Err(error.clone());
        }
        let head = StreamPart::Head {
            status: self.status,
            reason: String::new(),
            headers: vec![("content-type".into(), "text/event-stream".into())],
        };
        if !each(head) {
            return Ok(StreamEnd::default());
        }
        for piece in &self.body {
            if !each(StreamPart::Data(piece.clone())) {
                self.stopped.store(true, Ordering::SeqCst);
                return Ok(StreamEnd::default());
            }
        }
        if self.hold {
            loop {
                std::thread::sleep(Duration::from_millis(10));
                if !each(StreamPart::Data(": keep-alive\n\n".into())) {
                    self.stopped.store(true, Ordering::SeqCst);
                    break;
                }
            }
        }
        Ok(StreamEnd::default())
    }
}

fn sse(events: &[Value]) -> Vec<String> {
    events
        .iter()
        .map(|event| {
            let kind = event["type"].as_str().unwrap_or_default();
            format!("event: {kind}\ndata: {event}\n\n")
        })
        .collect()
}

fn answer_events() -> Vec<Value> {
    vec![
        json!({ "type": "message_start", "message": { "id": "msg_1", "type": "message", "role": "assistant", "model": "claude-opus-5-5", "content": [], "stop_reason": null, "usage": { "input_tokens": 12, "output_tokens": 1 } } }),
        json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "text", "text": "" } }),
        json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "text_delta", "text": "Hello" } }),
        json!({ "type": "ping" }),
        json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "text_delta", "text": ", world" } }),
        json!({ "type": "content_block_stop", "index": 0 }),
        json!({ "type": "content_block_start", "index": 1, "content_block": { "type": "tool_use", "id": "toolu_1", "name": "read_file", "input": {} } }),
        json!({ "type": "content_block_delta", "index": 1, "delta": { "type": "input_json_delta", "partial_json": "{\"path\": \"a" } }),
        json!({ "type": "content_block_delta", "index": 1, "delta": { "type": "input_json_delta", "partial_json": ".rs\"}" } }),
        json!({ "type": "content_block_stop", "index": 1 }),
        json!({ "type": "message_delta", "delta": { "stop_reason": "tool_use", "stop_sequence": null }, "usage": { "output_tokens": 30 } }),
        json!({ "type": "message_stop" }),
    ]
}

fn endpoint(net: Arc<Scripted>) -> Endpoint {
    Endpoint {
        net,
        key: "sk-test".into(),
        base_url: "https://api.anthropic.com".into(),
    }
}

fn args(model: &str) -> StreamArgs {
    StreamArgs {
        stream: "ai-1".into(),
        model: model.into(),
        request: Request {
            system: vec![],
            messages: vec![Message::user("hi")],
            tools: vec![],
            max_tokens: 1000,
            options: Options::default(),
        },
    }
}

#[test]
fn an_answer_streams_through_the_ide_network_as_deltas() {
    let net = Scripted::new(200, sse(&answer_events()));
    let plugin = AnthropicPlugin::default();
    let mut accumulator = Accumulator::new();
    plugin
        .answer(
            &endpoint(Arc::clone(&net)),
            &args("claude-opus-5-5"),
            true,
            &|| false,
            &mut |deltas| {
                for delta in deltas {
                    accumulator.push(delta).expect("delta");
                }
            },
        )
        .expect("answer");
    let response = accumulator.finish().expect("response");
    assert_eq!(response.message.text(), "Hello, world");
    assert_eq!(response.stop, StopReason::ToolUse);
    assert_eq!(response.usage.input, 12);
    assert_eq!(response.usage.output, 30);
    let (id, name, input) = response.message.tool_uses().next().expect("tool use");
    assert_eq!(
        (id, name, input),
        ("toolu_1", "read_file", &json!({ "path": "a.rs" }))
    );

    let seen = net.seen.lock().expect("seen");
    let request = &seen[0];
    assert_eq!(request.method, "POST");
    assert!(
        request
            .url
            .starts_with("https://api.anthropic.com/v1/messages"),
        "{}",
        request.url
    );
    let header = |name: &str| {
        request
            .headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.clone())
    };
    assert_eq!(header("authorization").as_deref(), Some("Bearer sk-test"));
    assert!(header("anthropic-version").is_some());
    assert!(header("anthropic-beta").is_some_and(|b| b.contains(super::wire::FALLBACK_BETA)));
    let body: Value = serde_json::from_str(request.body.as_deref().unwrap_or("{}")).expect("body");
    assert_eq!(body["stream"], true);
    assert_eq!(body["fallbacks"], "default");
}

#[test]
fn the_api_refusals_become_the_ide_codes() {
    let error_body = |kind: &str| {
        vec![json!({ "type": "error", "error": { "type": kind, "message": "nope" } }).to_string()]
    };
    for (status, kind, code) in [
        (401, "authentication_error", "ai.unauthorized"),
        (429, "rate_limit_error", "ai.rate-limited"),
        (529, "overloaded_error", "ai.overloaded"),
        (400, "invalid_request_error", "ai.request-invalid"),
    ] {
        let net = Scripted::new(status, error_body(kind));
        let error = AnthropicPlugin::default()
            .answer(
                &endpoint(net),
                &args("claude-haiku-5-5"),
                false,
                &|| false,
                &mut |_| {},
            )
            .expect_err("refused");
        assert_eq!(error.code(), code, "{status}");
    }
    let mut denied = Scripted::new(200, vec![]);
    if let Some(net) = Arc::get_mut(&mut denied) {
        net.fail = Some(Error::new("net.denied").with("host", "api.anthropic.com"));
    }
    let error = AnthropicPlugin::default()
        .answer(
            &endpoint(denied),
            &args("claude-haiku-5-5"),
            false,
            &|| false,
            &mut |_| {},
        )
        .expect_err("denied");
    assert_eq!(
        error.code(),
        "net.denied",
        "the IDE's own error comes through"
    );
}

#[test]
fn a_stopped_answer_stops_reading() {
    let mut net = Scripted::new(200, sse(&answer_events()[..3]));
    if let Some(net) = Arc::get_mut(&mut net) {
        net.hold = true;
    }
    let stop = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&stop);
    let mut got = Vec::new();
    let error = AnthropicPlugin::default()
        .answer(
            &endpoint(Arc::clone(&net)),
            &args("claude-haiku-5-5"),
            false,
            &|| flag.load(Ordering::SeqCst),
            &mut |deltas| {
                if deltas
                    .iter()
                    .any(|d| matches!(d, Delta::Text { text, .. } if text == "Hello"))
                {
                    stop.store(true, Ordering::SeqCst);
                }
                got.extend(deltas);
            },
        )
        .expect_err("stopped");
    assert!(error.is_cancelled());
    for _ in 0..100 {
        if net.stopped.load(Ordering::SeqCst) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        net.stopped.load(Ordering::SeqCst),
        "the IDE's network is told to stop"
    );
}
