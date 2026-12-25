use anthropic::types::beta::messages::MessageCreateParams;
use devforge_ai::{
    Block, Delta, Effort, Message, Options, Request, Role, StopReason, SystemPart, ToolDef,
};
use serde_json::{Value, json};

use super::{PROVIDER, body, deltas, falls_back, status_error};

fn request() -> Request {
    Request {
        system: vec![
            SystemPart {
                text: "You are an IDE.".into(),
                cache: true,
            },
            SystemPart {
                text: "Today".into(),
                cache: false,
            },
        ],
        messages: vec![
            Message::user("Read a.rs"),
            Message {
                role: Role::Assistant,
                content: vec![
                    Block::Thinking {
                        text: String::new(),
                        signature: Some("sig".into()),
                        data: None,
                    },
                    Block::Thinking {
                        text: String::new(),
                        signature: None,
                        data: Some(json!({ "type": "redacted_thinking", "data": "xyz" })),
                    },
                    Block::Thinking {
                        text: "unsigned".into(),
                        signature: None,
                        data: None,
                    },
                    Block::text(""),
                    Block::Opaque {
                        provider: "other".into(),
                        data: json!({}),
                    },
                    Block::Opaque {
                        provider: PROVIDER.into(),
                        data: json!({ "type": "fallback", "from": { "model": "a" }, "to": { "model": "b" } }),
                    },
                    Block::ToolUse {
                        id: "t1".into(),
                        name: "read_file".into(),
                        input: json!({ "path": "a.rs" }),
                    },
                ],
            },
            Message {
                role: Role::User,
                content: vec![
                    Block::ToolResult {
                        tool_use_id: "t1".into(),
                        content: "fn main() {}".into(),
                        is_error: false,
                        pictures: Vec::new(),
                    },
                    Block::Image {
                        media_type: "image/png".into(),
                        data: "AAAA".into(),
                    },
                ],
            },
        ],
        tools: vec![ToolDef {
            name: "read_file".into(),
            description: "Reads a file".into(),
            input_schema: json!({ "type": "object", "properties": { "path": { "type": "string" } } }),
        }],
        max_tokens: 64000,
        options: Options {
            effort: Some(Effort::High),
            show_thinking: true,
            cache_history: true,
            stop: vec!["END".into()],
            extra: json!({ "metadata": { "user_id": "u" } }),
        },
    }
}

#[test]
fn the_request_is_written_in_the_api_wire_form() {
    let body = body("claude-opus-5-5", &request(), true);
    assert_eq!(body["model"], "claude-opus-5-5");
    assert_eq!(body["max_tokens"], 64000);
    assert_eq!(
        body["system"],
        json!([
            { "type": "text", "text": "You are an IDE.", "cache_control": { "type": "ephemeral" } },
            { "type": "text", "text": "Today" },
        ])
    );
    assert_eq!(
        body["thinking"],
        json!({ "type": "adaptive", "display": "summarized" })
    );
    assert_eq!(body["output_config"], json!({ "effort": "high" }));
    assert_eq!(body["cache_control"], json!({ "type": "ephemeral" }));
    assert_eq!(body["stop_sequences"], json!(["END"]));
    assert_eq!(body["fallbacks"], "default");
    assert_eq!(body["metadata"], json!({ "user_id": "u" }));
    assert_eq!(body["tools"][0]["eager_input_streaming"], true);
    assert_eq!(body["tools"][0]["input_schema"]["type"], "object");
    let assistant: Vec<&str> = body["messages"][1]["content"]
        .as_array()
        .expect("content")
        .iter()
        .map(|b| b["type"].as_str().unwrap_or_default())
        .collect();
    assert_eq!(
        assistant,
        ["thinking", "redacted_thinking", "fallback", "tool_use"],
        "unsigned reasoning, empty text and other providers' blocks are left out"
    );
    assert_eq!(body["messages"][2]["content"][0]["tool_use_id"], "t1");
    assert_eq!(
        body["messages"][2]["content"][1]["source"]["media_type"],
        "image/png"
    );
    // The SDK takes the body as its params.
    let params: MessageCreateParams = serde_json::from_value(body.clone()).expect("params");
    assert_eq!(
        serde_json::to_value(&params).expect("json")["model"],
        body["model"]
    );
}

#[test]
fn only_models_the_api_can_move_ask_for_fallbacks() {
    assert!(falls_back("claude-opus-5-5", true));
    assert!(!falls_back("claude-opus-5-5", false));
    assert!(!falls_back("claude-haiku-5-5", true));
    let mut plain = request();
    plain.options = Options::default();
    let body = body("claude-haiku-5-5", &plain, false);
    assert_eq!(body["thinking"], json!({ "type": "adaptive" }));
    for key in [
        "fallbacks",
        "output_config",
        "cache_control",
        "stop_sequences",
    ] {
        assert!(body.get(key).is_none(), "{key}");
    }
}

fn of(event: Value) -> Vec<Delta> {
    deltas(&event)
}

#[test]
fn stream_events_become_deltas() {
    assert_eq!(
        of(
            json!({ "type": "message_start", "message": { "model": "claude-opus-5-5", "usage": { "input_tokens": 10, "cache_read_input_tokens": 4 } } })
        ),
        vec![
            Delta::Start {
                model: "claude-opus-5-5".into()
            },
            Delta::Usage {
                usage: devforge_ai::Usage {
                    input: 10,
                    cache_read: 4,
                    ..Default::default()
                }
            },
        ]
    );
    assert_eq!(
        of(
            json!({ "type": "content_block_start", "index": 2, "content_block": { "type": "tool_use", "id": "t", "name": "x", "input": {} } })
        ),
        vec![Delta::ToolUseStart {
            index: 2,
            id: "t".into(),
            name: "x".into()
        }]
    );
    assert_eq!(
        of(
            json!({ "type": "content_block_delta", "index": 2, "delta": { "type": "input_json_delta", "partial_json": "{\"a\"" } })
        ),
        vec![Delta::ToolInput {
            index: 2,
            json: "{\"a\"".into()
        }]
    );
    assert_eq!(
        of(
            json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "signature_delta", "signature": "s" } })
        ),
        vec![Delta::ThinkingData {
            index: 0,
            signature: Some("s".into()),
            data: None
        }]
    );
    let fallback = json!({ "type": "fallback", "from": { "model": "a" }, "to": { "model": "b" } });
    assert_eq!(
        of(json!({ "type": "content_block_start", "index": 3, "content_block": fallback })),
        vec![Delta::Fallback {
            index: 3,
            from: "a".into(),
            to: "b".into(),
            provider: PROVIDER.into(),
            data: fallback.clone()
        }]
    );
    assert_eq!(
        of(
            json!({ "type": "message_delta", "delta": { "stop_reason": "model_context_window_exceeded" }, "usage": { "output_tokens": 7 } })
        ),
        vec![
            Delta::Usage {
                usage: devforge_ai::Usage {
                    output: 7,
                    ..Default::default()
                }
            },
            Delta::Stop {
                reason: StopReason::MaxTokens
            },
        ]
    );
    assert!(of(json!({ "type": "ping" })).is_empty());
    assert!(of(json!({ "type": "content_block_delta", "index": 1, "delta": { "type": "citations_delta" } })).is_empty());
}

#[test]
fn a_refused_request_always_has_a_reason() {
    let reason = |error: devforge_base::Error| error.param("reason").cloned();
    assert_eq!(
        reason(status_error(400, Some("bad"), None)),
        Some(devforge_base::ParamValue::Text("bad".into()))
    );
    assert_eq!(
        reason(status_error(404, None, None)),
        Some(devforge_base::ParamValue::Text("HTTP 404".into()))
    );
}

#[test]
fn the_pictures_of_a_tool_are_parts_of_its_answer() {
    let pictures = [devforge_ai::Picture {
        media_type: "image/png".into(),
        data: "AAAA".into(),
    }];
    assert_eq!(super::answered("seen", &[]), json!("seen"));
    assert_eq!(
        super::answered("seen", &pictures),
        json!([
            { "type": "text", "text": "seen" },
            { "type": "image", "source": { "type": "base64", "media_type": "image/png", "data": "AAAA" } },
        ])
    );
}
