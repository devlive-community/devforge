use devforge_ai::{
    Block, Delta, Effort, FimRequest, Message, Options, Request, Role, StopReason, SystemPart,
    ToolDef, Usage,
};
use serde_json::json;

use super::{Dialect, Reader, body, fim_body, fim_text, models, status_error};

fn request() -> Request {
    Request {
        system: vec![
            SystemPart {
                text: "Be brief.".into(),
                cache: true,
            },
            SystemPart {
                text: "Java project".into(),
                cache: false,
            },
        ],
        messages: vec![
            Message {
                role: Role::User,
                content: vec![
                    Block::text("What is this?"),
                    Block::Image {
                        media_type: "image/png".into(),
                        data: "AAAA".into(),
                    },
                ],
            },
            Message {
                role: Role::Assistant,
                content: vec![
                    Block::Thinking {
                        text: "hmm".into(),
                        signature: None,
                        data: None,
                    },
                    Block::text("Let me read it."),
                    Block::ToolUse {
                        id: "c1".into(),
                        name: "read".into(),
                        input: json!({ "path": "a" }),
                    },
                ],
            },
            Message {
                role: Role::User,
                content: vec![Block::ToolResult {
                    tool_use_id: "c1".into(),
                    content: "gone".into(),
                    is_error: true,
                    pictures: Vec::new(),
                }],
            },
        ],
        tools: vec![ToolDef {
            name: "read".into(),
            description: "Reads".into(),
            input_schema: json!({ "type": "object" }),
        }],
        max_tokens: 4096,
        options: Options {
            effort: Some(Effort::Xhigh),
            stop: vec!["END".into()],
            ..Options::default()
        },
    }
}

#[test]
fn the_request_is_written_as_chat_completions() {
    let body = body("gpt-x", &request(), Dialect { openai: true });
    assert_eq!(
        body["messages"][0],
        json!({ "role": "system", "content": "Be brief.\n\nJava project" })
    );
    assert_eq!(
        body["messages"][1]["content"][1]["image_url"]["url"],
        "data:image/png;base64,AAAA"
    );
    assert_eq!(body["messages"][2]["content"], "Let me read it.");
    assert_eq!(
        body["messages"][2]["tool_calls"][0]["function"]["arguments"],
        "{\"path\":\"a\"}"
    );
    assert_eq!(
        body["messages"][3],
        json!({ "role": "tool", "tool_call_id": "c1", "content": "Error: gone" })
    );
    assert_eq!(body["tools"][0]["function"]["parameters"]["type"], "object");
    assert_eq!(body["max_completion_tokens"], 4096);
    assert_eq!(body["reasoning_effort"], "high");
    assert_eq!(body["stop"], json!(["END"]));
    assert_eq!(body["stream"], true);
    assert_eq!(body["stream_options"]["include_usage"], true);

    let plain = super::body("deepseek-chat", &request(), Dialect::default());
    assert_eq!(plain["max_tokens"], 4096);
    assert!(plain.get("reasoning_effort").is_none());
    assert!(plain.get("max_completion_tokens").is_none());
}

#[test]
fn chunks_become_numbered_blocks() {
    let mut reader = Reader::default();
    let mut all = Vec::new();
    for chunk in [
        json!({ "model": "deepseek-reasoner", "choices": [{ "delta": { "role": "assistant", "reasoning_content": "think" } }] }),
        json!({ "choices": [{ "delta": { "content": "Hi" } }] }),
        json!({ "choices": [{ "delta": { "content": " there" } }] }),
        json!({ "choices": [{ "delta": { "tool_calls": [{ "index": 0, "id": "c1", "function": { "name": "read", "arguments": "" } }] } }] }),
        json!({ "choices": [{ "delta": { "tool_calls": [{ "index": 0, "function": { "arguments": "{\"p\":1}" } }] } }] }),
        json!({ "choices": [{ "delta": {}, "finish_reason": "tool_calls" }] }),
        json!({ "choices": [], "usage": { "prompt_tokens": 9, "completion_tokens": 4, "prompt_cache_hit_tokens": 3 } }),
    ] {
        all.extend(reader.chunk(&chunk).expect("chunk"));
    }
    assert!(reader.finish().is_empty(), "already stopped");
    assert_eq!(
        all,
        vec![
            Delta::Start {
                model: "deepseek-reasoner".into()
            },
            Delta::Thinking {
                index: 0,
                text: "think".into()
            },
            Delta::BlockEnd { index: 0 },
            Delta::Text {
                index: 1,
                text: "Hi".into()
            },
            Delta::Text {
                index: 1,
                text: " there".into()
            },
            Delta::BlockEnd { index: 1 },
            Delta::ToolUseStart {
                index: 2,
                id: "c1".into(),
                name: "read".into()
            },
            Delta::ToolInput {
                index: 2,
                json: "{\"p\":1}".into()
            },
            Delta::BlockEnd { index: 2 },
            Delta::Stop {
                reason: StopReason::ToolUse
            },
            Delta::Usage {
                usage: Usage {
                    input: 6,
                    output: 4,
                    cache_read: 3,
                    cache_write: 0
                }
            },
        ]
    );
    let mut quiet = Reader::default();
    quiet
        .chunk(&json!({ "model": "m", "choices": [{ "delta": { "content": "x" } }] }))
        .expect("chunk");
    assert_eq!(
        quiet.finish(),
        vec![
            Delta::BlockEnd { index: 0 },
            Delta::Stop {
                reason: StopReason::EndTurn
            }
        ]
    );
    let error = Reader::default()
        .chunk(&json!({ "error": { "message": "boom" } }))
        .expect_err("error chunk");
    assert_eq!(error.code(), "ai.provider-unavailable");
}

#[test]
fn models_fim_and_failures() {
    let listed = models(
        &json!({ "data": [{ "id": "qwen2.5-coder" }, { "id": "nomic-embed-text" }] }),
        true,
    );
    assert_eq!(listed.len(), 2);
    assert!(listed[0].can(devforge_ai::Capability::Fim));
    assert!(listed[1].can(devforge_ai::Capability::Embedding));
    assert!(!listed[1].can(devforge_ai::Capability::Tools));

    let request = FimRequest {
        prefix: "fn a(".into(),
        suffix: ")".into(),
        max_tokens: 32,
        stop: vec!["\n".into()],
    };
    let body = fim_body("coder", &request);
    assert_eq!(
        (body["prompt"].as_str(), body["suffix"].as_str()),
        (Some("fn a("), Some(")"))
    );
    assert_eq!(body["stop"], json!(["\n"]));
    assert_eq!(
        fim_text(&json!({ "choices": [{ "text": "x: i32" }] })).expect("text"),
        "x: i32"
    );

    let limited = status_error(429, r#"{"error":{"message":"slow down"}}"#, Some("2"));
    assert_eq!(limited.code(), "ai.rate-limited");
    assert_eq!(
        limited.param("retryAfterMs"),
        Some(&devforge_base::ParamValue::Int(2000))
    );
    assert_eq!(status_error(401, "{}", None).code(), "ai.unauthorized");
    assert_eq!(status_error(503, "busy", None).code(), "ai.overloaded");
    assert_eq!(
        status_error(404, "no model", None).code(),
        "ai.request-invalid"
    );
    // A message may name the reason, so there always is one.
    assert_eq!(
        status_error(400, "", None).param("reason"),
        Some(&devforge_base::ParamValue::Text("HTTP 400".into()))
    );
}

#[test]
fn the_pictures_of_a_tool_come_after_all_answers() {
    let result = |id: &str, pictures: Vec<devforge_ai::Picture>| Block::ToolResult {
        tool_use_id: id.into(),
        content: "seen".into(),
        is_error: false,
        pictures,
    };
    let picture = devforge_ai::Picture {
        media_type: "image/png".into(),
        data: "AAAA".into(),
    };
    let message = Message {
        role: Role::User,
        content: vec![result("a", vec![picture]), result("b", Vec::new())],
    };
    let mut out = Vec::new();
    super::messages(&message, &mut out);
    assert_eq!(out[0]["tool_call_id"], "a");
    assert_eq!(out[1]["tool_call_id"], "b");
    assert_eq!(out[2]["role"], "user");
    assert_eq!(
        out[2]["content"][1]["image_url"]["url"],
        "data:image/png;base64,AAAA"
    );
    assert_eq!(out.len(), 3);
}
