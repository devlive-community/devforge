//! The OpenAI chat completions protocol: the provider-neutral request as its body, its stream's
//! chunks as deltas, model lists, fill-in-the-middle, and its failures as the IDE's codes.

use std::collections::HashMap;

use devforge_ai::{
    Block, Capability, Delta, Effort, FimRequest, Message, ModelInfo, Request, Role, StopReason,
    Usage,
};
use devforge_base::{Error, Result};
use serde_json::{Map, Value, json};

/// What a service speaks beyond the common protocol.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Dialect {
    /// `max_completion_tokens` and `reasoning_effort`, as OpenAI takes them.
    pub openai: bool,
}

fn text_of(content: &[Block]) -> String {
    content
        .iter()
        .filter_map(|block| match block {
            Block::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn image(media_type: &str, data: &str) -> Value {
    json!({
        "type": "image_url",
        "image_url": { "url": format!("data:{media_type};base64,{data}") },
    })
}

/// The protocol's messages for one of ours: tool results become `tool` messages of their own.
fn messages(message: &Message, out: &mut Vec<Value>) {
    match message.role {
        Role::User => {
            // The protocol takes pictures only from the user, so a tool's follow its answer.
            let mut shown = Vec::new();
            for block in &message.content {
                if let Block::ToolResult {
                    tool_use_id,
                    content,
                    is_error,
                    pictures,
                } = block
                {
                    let content = if *is_error {
                        format!("Error: {content}")
                    } else {
                        content.clone()
                    };
                    out.push(
                        json!({ "role": "tool", "tool_call_id": tool_use_id, "content": content }),
                    );
                    if !pictures.is_empty() {
                        let of = format!("The pictures of the answer to tool call {tool_use_id}:");
                        shown.push(json!({ "type": "text", "text": of }));
                        shown.extend(pictures.iter().map(|p| image(&p.media_type, &p.data)));
                    }
                }
            }
            let images = message
                .content
                .iter()
                .any(|block| matches!(block, Block::Image { .. }));
            let text = text_of(&message.content);
            if images || !shown.is_empty() {
                shown.extend(message.content.iter().filter_map(|block| match block {
                    Block::Text { text } if !text.is_empty() => {
                        Some(json!({ "type": "text", "text": text }))
                    }
                    Block::Image { media_type, data } => Some(image(media_type, data)),
                    _ => None,
                }));
                out.push(json!({ "role": "user", "content": shown }));
            } else if !text.is_empty() {
                out.push(json!({ "role": "user", "content": text }));
            }
        }
        Role::Assistant => {
            let calls: Vec<Value> = message
                .tool_uses()
                .map(|(id, name, input)| {
                    json!({
                        "id": id,
                        "type": "function",
                        "function": { "name": name, "arguments": input.to_string() },
                    })
                })
                .collect();
            let text = text_of(&message.content);
            if text.is_empty() && calls.is_empty() {
                return;
            }
            let mut reply = json!({ "role": "assistant", "content": if text.is_empty() { Value::Null } else { json!(text) } });
            if !calls.is_empty() {
                reply["tool_calls"] = Value::Array(calls);
            }
            out.push(reply);
        }
    }
}

/// The protocol's effort: three levels, the higher ones folded into `high`.
fn effort(effort: Effort) -> &'static str {
    match effort {
        Effort::Low => "low",
        Effort::Medium => "medium",
        Effort::High | Effort::Xhigh | Effort::Max => "high",
    }
}

/// The body of `POST <base>/chat/completions` streaming the answer to `request`.
pub fn body(model: &str, request: &Request, dialect: Dialect) -> Value {
    let mut body = Map::new();
    body.insert("model".into(), json!(model));
    let mut out = Vec::new();
    let system: Vec<&str> = request.system.iter().map(|p| p.text.as_str()).collect();
    if !system.is_empty() {
        out.push(json!({ "role": "system", "content": system.join("\n\n") }));
    }
    for message in &request.messages {
        messages(message, &mut out);
    }
    body.insert("messages".into(), Value::Array(out));
    if !request.tools.is_empty() {
        let tools: Vec<Value> = request
            .tools
            .iter()
            .map(|tool| {
                json!({
                    "type": "function",
                    "function": {
                        "name": tool.name,
                        "description": tool.description,
                        "parameters": tool.input_schema,
                    },
                })
            })
            .collect();
        body.insert("tools".into(), Value::Array(tools));
    }
    let limit = if dialect.openai {
        "max_completion_tokens"
    } else {
        "max_tokens"
    };
    body.insert(limit.into(), json!(request.max_tokens));
    if dialect.openai
        && let Some(level) = request.options.effort
    {
        body.insert("reasoning_effort".into(), json!(effort(level)));
    }
    if !request.options.stop.is_empty() {
        body.insert("stop".into(), json!(request.options.stop));
    }
    body.insert("stream".into(), json!(true));
    body.insert("stream_options".into(), json!({ "include_usage": true }));
    if let Value::Object(extra) = &request.options.extra {
        for (key, value) in extra {
            body.insert(key.clone(), value.clone());
        }
    }
    Value::Object(body)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Text,
    Thinking,
    Tool(u64),
}

/// Reads the chunks of one answer into deltas, numbering its blocks.
#[derive(Debug, Default)]
pub struct Reader {
    started: bool,
    next: u32,
    open: Option<(Kind, u32)>,
    tools: HashMap<u64, u32>,
    stopped: bool,
}

fn stop_reason(reason: &str) -> StopReason {
    match reason {
        "stop" => StopReason::EndTurn,
        "tool_calls" | "function_call" => StopReason::ToolUse,
        "length" => StopReason::MaxTokens,
        "content_filter" => StopReason::Refusal,
        _ => StopReason::Other,
    }
}

impl Reader {
    /// The block for `kind`, opening it (and closing the one before) when it is new.
    fn block(&mut self, kind: Kind, deltas: &mut Vec<Delta>) -> (u32, bool) {
        if let Some((open, index)) = self.open
            && open == kind
        {
            return (index, false);
        }
        self.close(deltas);
        let index = self.next;
        self.next += 1;
        self.open = Some((kind, index));
        (index, true)
    }

    fn close(&mut self, deltas: &mut Vec<Delta>) {
        if let Some((_, index)) = self.open.take() {
            deltas.push(Delta::BlockEnd { index });
        }
    }

    /// The deltas of one chunk (the JSON of one `data:` line).
    pub fn chunk(&mut self, chunk: &Value) -> Result<Vec<Delta>, Error> {
        if let Some(error) = chunk.get("error") {
            let reason = error["message"].as_str().unwrap_or("error").to_string();
            return Err(Error::new("ai.provider-unavailable").with("reason", reason));
        }
        let mut deltas = Vec::new();
        if !self.started {
            self.started = true;
            deltas.push(Delta::Start {
                model: chunk["model"].as_str().unwrap_or_default().to_string(),
            });
        }
        let choice = &chunk["choices"][0];
        let delta = &choice["delta"];
        let reasoning = delta["reasoning_content"]
            .as_str()
            .or_else(|| delta["reasoning"].as_str())
            .unwrap_or_default();
        if !reasoning.is_empty() {
            let (index, _) = self.block(Kind::Thinking, &mut deltas);
            deltas.push(Delta::Thinking {
                index,
                text: reasoning.to_string(),
            });
        }
        if let Some(text) = delta["content"].as_str().filter(|t| !t.is_empty()) {
            let (index, _) = self.block(Kind::Text, &mut deltas);
            deltas.push(Delta::Text {
                index,
                text: text.to_string(),
            });
        }
        for call in delta["tool_calls"].as_array().into_iter().flatten() {
            let slot = call["index"].as_u64().unwrap_or_default();
            let index = match self.tools.get(&slot) {
                Some(&index) => index,
                None => {
                    let (index, _) = self.block(Kind::Tool(slot), &mut deltas);
                    self.tools.insert(slot, index);
                    deltas.push(Delta::ToolUseStart {
                        index,
                        id: call["id"]
                            .as_str()
                            .map_or_else(|| format!("call_{index}"), str::to_string),
                        name: call["function"]["name"]
                            .as_str()
                            .unwrap_or_default()
                            .to_string(),
                    });
                    index
                }
            };
            if let Some(json) = call["function"]["arguments"]
                .as_str()
                .filter(|a| !a.is_empty())
            {
                deltas.push(Delta::ToolInput {
                    index,
                    json: json.to_string(),
                });
            }
        }
        if let Some(reason) = choice["finish_reason"].as_str() {
            self.close(&mut deltas);
            self.stopped = true;
            deltas.push(Delta::Stop {
                reason: stop_reason(reason),
            });
        }
        if let Some(usage) = chunk.get("usage").filter(|u| u.is_object()) {
            let count = |value: &Value| value.as_u64().unwrap_or_default();
            let cached = count(&usage["prompt_tokens_details"]["cached_tokens"])
                .max(count(&usage["prompt_cache_hit_tokens"]));
            deltas.push(Delta::Usage {
                usage: Usage {
                    // Here the cached ones are among those of the prompt.
                    input: count(&usage["prompt_tokens"]).saturating_sub(cached),
                    output: count(&usage["completion_tokens"]),
                    cache_read: cached,
                    cache_write: 0,
                },
            });
        }
        Ok(deltas)
    }

    /// What ends an answer whose service sent no finish reason.
    pub fn finish(&mut self) -> Vec<Delta> {
        let mut deltas = Vec::new();
        if !self.stopped {
            self.close(&mut deltas);
            self.stopped = true;
            deltas.push(Delta::Stop {
                reason: StopReason::EndTurn,
            });
        }
        deltas
    }
}

/// The models a `GET <base>/models` answer lists, with what can be guessed of them.
pub fn models(answer: &Value, fim: bool) -> Vec<ModelInfo> {
    answer["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|model| model["id"].as_str())
        .map(|id| {
            let embedding = id.contains("embed");
            let mut capabilities = Vec::new();
            if embedding {
                capabilities.push(Capability::Embedding);
            } else {
                capabilities.push(Capability::Tools);
                if fim {
                    capabilities.push(Capability::Fim);
                }
            }
            ModelInfo {
                id: id.to_string(),
                title: None,
                context: 128_000,
                max_output: 8192,
                capabilities,
                efforts: Vec::new(),
            }
        })
        .collect()
}

/// The vectors a `POST …/embeddings` answer holds, in the order of the texts, which the service
/// may not keep. Errors: `ai.stream-invalid`.
pub fn embeddings(answer: &Value) -> Result<Value> {
    let invalid = || Error::new("ai.stream-invalid").with("reason", "no embeddings");
    let mut listed: Vec<(u64, &Value)> = answer["data"]
        .as_array()
        .ok_or_else(invalid)?
        .iter()
        .enumerate()
        .map(|(i, one)| {
            let place = one["index"]
                .as_u64()
                .unwrap_or_else(|| u64::try_from(i).unwrap_or(u64::MAX));
            (place, &one["embedding"])
        })
        .collect();
    if listed.iter().any(|(_, vector)| !vector.is_array()) {
        return Err(invalid());
    }
    listed.sort_by_key(|(place, _)| *place);
    let usage = &answer["usage"];
    let tokens = usage["prompt_tokens"]
        .as_u64()
        .or_else(|| usage["total_tokens"].as_u64())
        .unwrap_or_default();
    Ok(json!({
        "vectors": listed.into_iter().map(|(_, vector)| vector).collect::<Vec<_>>(),
        "tokens": tokens,
    }))
}

/// The body of `POST …/completions` filling in between `request`'s prefix and suffix.
pub fn fim_body(model: &str, request: &FimRequest) -> Value {
    let mut body = json!({
        "model": model,
        "prompt": request.prefix,
        "suffix": request.suffix,
        "max_tokens": request.max_tokens,
        "stream": false,
    });
    if !request.stop.is_empty() {
        body["stop"] = json!(request.stop);
    }
    body
}

/// The text a completions answer filled in.
pub fn fim_text(answer: &Value) -> Result<String, Error> {
    answer["choices"][0]["text"]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| Error::new("ai.stream-invalid").with("reason", "no completion text"))
}

/// The IDE's code for an answer with HTTP `status` and error `body`.
pub fn status_error(status: u16, body: &str, retry_after: Option<&str>) -> Error {
    let reason = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| {
            v["error"]["message"]
                .as_str()
                .or_else(|| v["error"].as_str())
                .or_else(|| v["message"].as_str())
                .map(str::to_string)
        })
        .unwrap_or_else(|| body.chars().take(300).collect());
    let error = match status {
        401 | 403 => Error::new("ai.unauthorized"),
        402 => Error::new("ai.billing"),
        429 => {
            let error = Error::new("ai.rate-limited");
            match retry_after.and_then(|s| s.trim().parse::<f64>().ok()) {
                // Whole seconds; a millisecond count would be far past any real wait.
                Some(seconds) if (0.0..3600.0).contains(&seconds) => {
                    error.with("retryAfterMs", (seconds * 1000.0).round() as i64)
                }
                _ => error,
            }
        }
        503 | 529 => Error::new("ai.overloaded"),
        500..=599 => Error::new("ai.provider-unavailable"),
        _ => Error::new("ai.request-invalid"),
    };
    if reason.trim().is_empty() {
        // Every message of these codes may name the reason; without the API's, the status is it.
        error.with("reason", format!("HTTP {status}"))
    } else {
        error.with("reason", reason)
    }
}

#[cfg(test)]
#[path = "wire_test.rs"]
mod tests;
