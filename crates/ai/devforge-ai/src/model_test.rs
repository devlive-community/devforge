use serde_json::json;

use super::{Accumulator, Block, Delta, Message, Request, Role, StopReason, ToolDef, Usage};

fn run(deltas: Vec<Delta>) -> devforge_base::Result<super::Response> {
    let mut accumulator = Accumulator::new();
    for delta in deltas {
        accumulator.push(delta)?;
    }
    accumulator.finish()
}

fn text(index: u32, text: &str) -> Delta {
    Delta::Text {
        index,
        text: text.into(),
    }
}

#[test]
fn deltas_build_the_message_in_block_order() {
    let response = run(vec![
        Delta::Start { model: "m".into() },
        Delta::Thinking {
            index: 0,
            text: "Let me ".into(),
        },
        Delta::Thinking {
            index: 0,
            text: "see".into(),
        },
        Delta::ThinkingData {
            index: 0,
            signature: Some("sig".into()),
            data: None,
        },
        Delta::BlockEnd { index: 0 },
        text(1, "Hello, "),
        text(1, "world"),
        Delta::BlockEnd { index: 1 },
        Delta::ToolUseStart {
            index: 2,
            id: "t1".into(),
            name: "read_file".into(),
        },
        Delta::ToolInput {
            index: 2,
            json: "{\"path\":".into(),
        },
        Delta::ToolInput {
            index: 2,
            json: "\"a.rs\"}".into(),
        },
        Delta::BlockEnd { index: 2 },
        Delta::Usage {
            usage: Usage {
                input: 10,
                cache_read: 5,
                ..Usage::default()
            },
        },
        Delta::Usage {
            usage: Usage {
                output: 7,
                ..Usage::default()
            },
        },
        Delta::Stop {
            reason: StopReason::ToolUse,
        },
    ])
    .expect("response");
    assert_eq!(response.model, "m");
    assert_eq!(response.stop, StopReason::ToolUse);
    assert_eq!(
        response.usage,
        Usage {
            input: 10,
            output: 7,
            cache_read: 5,
            cache_write: 0
        }
    );
    assert_eq!(
        response.message.content,
        vec![
            Block::Thinking {
                text: "Let me see".into(),
                signature: Some("sig".into()),
                data: None
            },
            Block::text("Hello, world"),
            Block::ToolUse {
                id: "t1".into(),
                name: "read_file".into(),
                input: json!({ "path": "a.rs" })
            },
        ]
    );
    assert_eq!(response.message.text(), "Hello, world");
    assert_eq!(response.message.tool_uses().count(), 1);
    assert!(!response.dropped_tool_use);
}

#[test]
fn a_tool_call_cut_off_is_dropped_not_taken_as_finished() {
    let open = run(vec![
        text(0, "I will read it."),
        Delta::ToolUseStart {
            index: 1,
            id: "t".into(),
            name: "read_file".into(),
        },
        Delta::ToolInput {
            index: 1,
            json: "{\"pa".into(),
        },
        Delta::Stop {
            reason: StopReason::MaxTokens,
        },
    ])
    .expect("response");
    assert_eq!(open.message.content, vec![Block::text("I will read it.")]);
    assert!(open.dropped_tool_use);

    let closed_but_cut = run(vec![
        Delta::ToolUseStart {
            index: 0,
            id: "t".into(),
            name: "read_file".into(),
        },
        Delta::ToolInput {
            index: 0,
            json: "{\"pa".into(),
        },
        Delta::BlockEnd { index: 0 },
        Delta::Stop {
            reason: StopReason::MaxTokens,
        },
    ])
    .expect("response");
    assert!(closed_but_cut.message.content.is_empty());
    assert!(closed_but_cut.dropped_tool_use);
}

#[test]
fn bad_tool_input_and_broken_streams_are_errors() {
    let bad = run(vec![
        Delta::ToolUseStart {
            index: 0,
            id: "t".into(),
            name: "x".into(),
        },
        Delta::ToolInput {
            index: 0,
            json: "[1]".into(),
        },
        Delta::BlockEnd { index: 0 },
        Delta::Stop {
            reason: StopReason::ToolUse,
        },
    ])
    .expect_err("not an object");
    assert_eq!(bad.code(), "ai.tool-input-invalid");
    let stray = run(vec![Delta::ToolInput {
        index: 3,
        json: "{}".into(),
    }])
    .expect_err("stray");
    assert_eq!(stray.code(), "ai.stream-invalid");
    let unended = run(vec![text(0, "hi")]).expect_err("no stop");
    assert_eq!(unended.code(), "ai.stream-invalid");
}

#[test]
fn an_empty_tool_input_is_an_empty_object_and_a_refusal_keeps_its_reason() {
    let response = run(vec![
        Delta::ToolUseStart {
            index: 0,
            id: "t".into(),
            name: "git_status".into(),
        },
        Delta::BlockEnd { index: 0 },
        Delta::Stop {
            reason: StopReason::Refusal,
        },
    ])
    .expect("response");
    assert_eq!(response.stop, StopReason::Refusal);
    assert_eq!(
        response
            .message
            .tool_uses()
            .next()
            .map(|(_, _, input)| input.clone()),
        Some(json!({}))
    );
}

#[test]
fn the_wire_form_is_tagged_and_camel_case() {
    let message = Message {
        role: Role::User,
        content: vec![Block::ToolResult {
            tool_use_id: "t".into(),
            content: "ok".into(),
            is_error: false,
            pictures: Vec::new(),
        }],
    };
    assert_eq!(
        serde_json::to_value(&message).expect("json"),
        json!({ "role": "user", "content": [{ "type": "toolResult", "toolUseId": "t", "content": "ok", "isError": false }] })
    );
    let delta: Delta =
        serde_json::from_value(json!({ "type": "toolInput", "index": 1, "json": "{" }))
            .expect("delta");
    assert_eq!(
        delta,
        Delta::ToolInput {
            index: 1,
            json: "{".into()
        }
    );
    let mut request = Request {
        system: vec![],
        messages: vec![Message::user("hi")],
        tools: ["b", "a"]
            .map(|name| ToolDef {
                name: name.into(),
                description: String::new(),
                input_schema: json!({ "type": "object" }),
            })
            .to_vec(),
        max_tokens: 100,
        options: super::Options::default(),
    };
    request.normalize();
    assert_eq!(request.tools[0].name, "a", "tools are sorted for the cache");
}

#[test]
fn a_fallback_keeps_the_text_and_drops_what_the_declining_model_reasoned_and_called() {
    let response = run(vec![
        Delta::Start {
            model: "big".into(),
        },
        Delta::Thinking {
            index: 0,
            text: "hmm".into(),
        },
        Delta::BlockEnd { index: 0 },
        text(1, "Partial "),
        Delta::BlockEnd { index: 1 },
        Delta::ToolUseStart {
            index: 2,
            id: "t".into(),
            name: "x".into(),
        },
        Delta::Fallback {
            index: 3,
            from: "big".into(),
            to: "other".into(),
            provider: "p".into(),
            data: json!({ "type": "fallback" }),
        },
        text(4, "answer"),
        Delta::BlockEnd { index: 4 },
        Delta::Stop {
            reason: StopReason::EndTurn,
        },
    ])
    .expect("response");
    assert_eq!(response.model, "other");
    assert_eq!(response.fell_back_from.as_deref(), Some("big"));
    assert_eq!(
        response.message.content,
        vec![
            Block::text("Partial "),
            Block::Opaque {
                provider: "p".into(),
                data: json!({ "type": "fallback" })
            },
            Block::text("answer"),
        ]
    );
    assert!(
        !response.dropped_tool_use,
        "a declined call is not a cut-off one"
    );
}
