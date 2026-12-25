//! The Messages API's wire form: the provider-neutral request written as the request body the
//! SDK sends, the stream's events read back as deltas, and the SDK's errors as the IDE's codes.

use anthropic::{CallError, StreamError};
use devforge_ai::{Block, Delta, Message, Picture, Request, Role, StopReason, Usage};
use devforge_base::Error;
use serde_json::{Map, Value, json};

/// The name opaque blocks of this provider carry.
pub const PROVIDER: &str = "anthropic";
/// The beta that lets the API answer a declined request with another model.
pub const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";
/// The models whose declined requests the API can move to another model.
const FALLBACK_MODELS: [&str; 3] = ["claude-opus-5-5", "claude-sonnet-5-5", "claude-fable-5-2"];

/// Whether the request for `model` asks for fallbacks, given the user's setting.
pub fn falls_back(model: &str, enabled: bool) -> bool {
    enabled && FALLBACK_MODELS.contains(&model)
}

fn image(media_type: &str, data: &str) -> Value {
    json!({
        "type": "image",
        "source": { "type": "base64", "media_type": media_type, "data": data },
    })
}

/// What a tool answered: a text, or parts when there are pictures.
fn answered(content: &str, pictures: &[Picture]) -> Value {
    if pictures.is_empty() {
        return json!(content);
    }
    let text = (!content.is_empty()).then(|| json!({ "type": "text", "text": content }));
    let pictures = pictures.iter().map(|p| image(&p.media_type, &p.data));
    text.into_iter().chain(pictures).collect()
}

/// A block as the API takes it, or `None` for one it cannot take back (empty text, reasoning
/// without its signature, another provider's opaque block).
fn block(block: &Block) -> Option<Value> {
    Some(match block {
        Block::Text { text } if text.is_empty() => return None,
        Block::Text { text } => json!({ "type": "text", "text": text }),
        Block::Image { media_type, data } => image(media_type, data),
        Block::ToolUse { id, name, input } => {
            json!({ "type": "tool_use", "id": id, "name": name, "input": input })
        }
        Block::ToolResult {
            tool_use_id,
            content,
            is_error,
            pictures,
        } => json!({
            "type": "tool_result",
            "tool_use_id": tool_use_id,
            "content": answered(content, pictures),
            "is_error": is_error,
        }),
        // A redacted block was kept whole; a readable one goes back with its signature.
        Block::Thinking {
            data: Some(data), ..
        } if data.get("type").is_some() => data.clone(),
        Block::Thinking {
            text,
            signature: Some(signature),
            ..
        } => json!({ "type": "thinking", "thinking": text, "signature": signature }),
        Block::Thinking { .. } => return None,
        Block::Opaque { provider, data } if provider == PROVIDER => data.clone(),
        Block::Opaque { .. } => return None,
    })
}

fn message(message: &Message) -> Option<Value> {
    let content: Vec<Value> = message.content.iter().filter_map(block).collect();
    let role = match message.role {
        Role::User => "user",
        Role::Assistant => "assistant",
    };
    (!content.is_empty()).then(|| json!({ "role": role, "content": content }))
}

/// The request body for `model`: adaptive thinking (summarized when the reasoning is shown), the
/// effort asked for, tools streaming their input, cache marks where the request says, and the
/// API's own fallbacks when `fallbacks`.
pub fn body(model: &str, request: &Request, fallbacks: bool) -> Value {
    let mut body = Map::new();
    body.insert("model".into(), json!(model));
    body.insert("max_tokens".into(), json!(request.max_tokens));
    if !request.system.is_empty() {
        let system: Vec<Value> = request
            .system
            .iter()
            .map(|part| {
                let mut text = json!({ "type": "text", "text": part.text });
                if part.cache {
                    text["cache_control"] = json!({ "type": "ephemeral" });
                }
                text
            })
            .collect();
        body.insert("system".into(), Value::Array(system));
    }
    let messages: Vec<Value> = request.messages.iter().filter_map(message).collect();
    body.insert("messages".into(), Value::Array(messages));
    if !request.tools.is_empty() {
        let tools: Vec<Value> = request
            .tools
            .iter()
            .map(|tool| {
                json!({
                    "name": tool.name,
                    "description": tool.description,
                    "input_schema": tool.input_schema,
                    "eager_input_streaming": true,
                })
            })
            .collect();
        body.insert("tools".into(), Value::Array(tools));
    }
    let mut thinking = json!({ "type": "adaptive" });
    if request.options.show_thinking {
        thinking["display"] = json!("summarized");
    }
    body.insert("thinking".into(), thinking);
    if let Some(effort) = request.options.effort {
        body.insert("output_config".into(), json!({ "effort": effort }));
    }
    if request.options.cache_history {
        body.insert("cache_control".into(), json!({ "type": "ephemeral" }));
    }
    if !request.options.stop.is_empty() {
        body.insert("stop_sequences".into(), json!(request.options.stop));
    }
    if fallbacks {
        body.insert("fallbacks".into(), json!("default"));
    }
    if let Value::Object(extra) = &request.options.extra {
        for (key, value) in extra {
            body.insert(key.clone(), value.clone());
        }
    }
    Value::Object(body)
}

fn index(event: &Value) -> u32 {
    event["index"]
        .as_u64()
        .and_then(|i| u32::try_from(i).ok())
        .unwrap_or_default()
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_string()
}

fn usage(value: &Value) -> Usage {
    let count = |key: &str| value[key].as_u64().unwrap_or_default();
    Usage {
        input: count("input_tokens"),
        output: count("output_tokens"),
        cache_read: count("cache_read_input_tokens"),
        cache_write: count("cache_creation_input_tokens"),
    }
}

fn stop_reason(reason: &str) -> StopReason {
    match reason {
        "end_turn" => StopReason::EndTurn,
        "tool_use" => StopReason::ToolUse,
        // Cut off either way: the last block may be incomplete.
        "max_tokens" | "model_context_window_exceeded" => StopReason::MaxTokens,
        "stop_sequence" => StopReason::StopSequence,
        "refusal" => StopReason::Refusal,
        "pause_turn" => StopReason::PauseTurn,
        _ => StopReason::Other,
    }
}

/// The deltas one stream event (in its wire form) stands for; none for what the IDE does not
/// use, such as pings or citations.
pub fn deltas(event: &Value) -> Vec<Delta> {
    let at = index(event);
    match event["type"].as_str().unwrap_or_default() {
        "message_start" => {
            let message = &event["message"];
            vec![
                Delta::Start {
                    model: text(&message["model"]),
                },
                Delta::Usage {
                    usage: usage(&message["usage"]),
                },
            ]
        }
        "content_block_start" => {
            let block = &event["content_block"];
            match block["type"].as_str().unwrap_or_default() {
                "text" => vec![Delta::Text {
                    index: at,
                    text: text(&block["text"]),
                }],
                "thinking" => vec![Delta::Thinking {
                    index: at,
                    text: text(&block["thinking"]),
                }],
                "redacted_thinking" => vec![Delta::ThinkingData {
                    index: at,
                    signature: None,
                    data: Some(block.clone()),
                }],
                "tool_use" => vec![Delta::ToolUseStart {
                    index: at,
                    id: text(&block["id"]),
                    name: text(&block["name"]),
                }],
                "fallback" => vec![Delta::Fallback {
                    index: at,
                    from: text(&block["from"]["model"]),
                    to: text(&block["to"]["model"]),
                    provider: PROVIDER.into(),
                    data: block.clone(),
                }],
                _ => Vec::new(),
            }
        }
        "content_block_delta" => {
            let delta = &event["delta"];
            match delta["type"].as_str().unwrap_or_default() {
                "text_delta" => vec![Delta::Text {
                    index: at,
                    text: text(&delta["text"]),
                }],
                "input_json_delta" => vec![Delta::ToolInput {
                    index: at,
                    json: text(&delta["partial_json"]),
                }],
                "thinking_delta" => vec![Delta::Thinking {
                    index: at,
                    text: text(&delta["thinking"]),
                }],
                "signature_delta" => vec![Delta::ThinkingData {
                    index: at,
                    signature: Some(text(&delta["signature"])),
                    data: None,
                }],
                _ => Vec::new(),
            }
        }
        "content_block_stop" => vec![Delta::BlockEnd { index: at }],
        "message_delta" => {
            let mut deltas = vec![Delta::Usage {
                usage: usage(&event["usage"]),
            }];
            if let Some(reason) = event["delta"]["stop_reason"].as_str() {
                deltas.push(Delta::Stop {
                    reason: stop_reason(reason),
                });
            }
            deltas
        }
        _ => Vec::new(),
    }
}

/// The code of an answer with HTTP `status`; `message` is the API's explanation.
fn status_error(
    status: u16,
    message: Option<&str>,
    retry_after: Option<std::time::Duration>,
) -> Error {
    let error = match status {
        401 | 403 => Error::new("ai.unauthorized"),
        402 => Error::new("ai.billing"),
        429 => {
            let error = Error::new("ai.rate-limited");
            match retry_after.and_then(|wait| i64::try_from(wait.as_millis()).ok()) {
                Some(ms) => error.with("retryAfterMs", ms),
                None => error,
            }
        }
        503 | 529 => Error::new("ai.overloaded"),
        500..=599 => Error::new("ai.provider-unavailable"),
        _ => Error::new("ai.request-invalid"),
    };
    match message {
        Some(message) => error.with("reason", message),
        // Every message of these codes may name the reason; without the API's, the status is it.
        None => error.with("reason", format!("HTTP {status}")),
    }
}

/// A failed call as the IDE's error code.
pub fn call_error(error: CallError) -> Error {
    match &error {
        CallError::Api(api) => {
            status_error(api.status().as_u16(), api.message(), api.retry_after())
        }
        CallError::Timeout(_) => Error::new("ai.provider-unavailable").with("reason", "timeout"),
        CallError::Connection(_) => {
            Error::new("ai.provider-unavailable").with("reason", error.to_string())
        }
        _ => Error::new("ai.stream-invalid").with("reason", error.to_string()),
    }
}

/// A failure in the middle of a stream as the IDE's error code.
pub fn stream_error(error: StreamError) -> Error {
    match &error {
        StreamError::Event(event) => match event.error_type().map(|t| t.to_string()).as_deref() {
            Some("overloaded_error") => Error::new("ai.overloaded"),
            Some("rate_limit_error") => Error::new("ai.rate-limited"),
            _ => Error::new("ai.provider-unavailable")
                .with("reason", event.message().unwrap_or_default()),
        },
        StreamError::Timeout(_) => Error::new("ai.provider-unavailable").with("reason", "timeout"),
        _ => Error::new("ai.provider-unavailable").with("reason", error.to_string()),
    }
}

#[cfg(test)]
#[path = "wire_test.rs"]
mod tests;
