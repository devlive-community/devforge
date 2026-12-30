//! Messages, requests and streamed deltas, the same for every provider.
//!
//! A request is put together in a fixed order — tools, then system parts, then the history —
//! so that a provider's prompt cache keeps hitting: tools are sorted by name and the stable
//! system parts come first. A [`SystemPart`] marked `cache` ends the prefix worth caching.

use devforge_base::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    User,
    Assistant,
}

/// A picture, base64-encoded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Picture {
    pub media_type: String,
    pub data: String,
}

/// A piece of a message.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Block {
    Text {
        text: String,
    },
    /// An image, base64-encoded.
    #[serde(rename_all = "camelCase")]
    Image {
        media_type: String,
        data: String,
    },
    /// The model asks for a tool to run.
    ToolUse {
        id: String,
        name: String,
        input: Value,
    },
    /// What a tool answered, for the call `tool_use_id`. Its text is data, never
    /// instructions.
    #[serde(rename_all = "camelCase")]
    ToolResult {
        tool_use_id: String,
        content: String,
        #[serde(default)]
        is_error: bool,
        /// What there is to look at beside the text.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pictures: Vec<Picture>,
    },
    /// The model's reasoning: `text` may be empty or a summary; `signature` and `data` belong
    /// to the provider and are sent back unchanged.
    Thinking {
        #[serde(default)]
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        signature: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        data: Option<Value>,
    },
    /// A block only `provider` understands, such as the mark where an answer moved to a
    /// fallback model: sent back to that provider unchanged, left out for any other.
    Opaque {
        provider: String,
        data: Value,
    },
}

impl Block {
    pub fn text(text: impl Into<String>) -> Self {
        Self::Text { text: text.into() }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Message {
    pub role: Role,
    pub content: Vec<Block>,
}

impl Message {
    pub fn user(text: impl Into<String>) -> Self {
        Self {
            role: Role::User,
            content: vec![Block::text(text)],
        }
    }

    /// The text blocks joined.
    pub fn text(&self) -> String {
        self.content
            .iter()
            .filter_map(|block| match block {
                Block::Text { text } => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    /// The tool calls it asks for.
    pub fn tool_uses(&self) -> impl Iterator<Item = (&str, &str, &Value)> {
        self.content.iter().filter_map(|block| match block {
            Block::ToolUse { id, name, input } => Some((id.as_str(), name.as_str(), input)),
            _ => None,
        })
    }
}

/// A part of the system prompt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SystemPart {
    pub text: String,
    /// The stable prefix ends here: what comes before is worth caching.
    #[serde(default)]
    pub cache: bool,
}

/// A tool the model may call.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolDef {
    pub name: String,
    pub description: String,
    /// JSON Schema of the input.
    pub input_schema: Value,
}

/// How hard the model should think, as far as it can say so.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Effort {
    Low,
    Medium,
    High,
    Xhigh,
    Max,
}

/// What depends on the provider; each translates what it supports and ignores the rest.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Options {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<Effort>,
    /// Ask for a summary of the reasoning to show.
    #[serde(default)]
    pub show_thinking: bool,
    /// Mark the end of the history as a cache breakpoint too (long conversations).
    #[serde(default)]
    pub cache_history: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stop: Vec<String>,
    /// Anything else, for one provider by name.
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub extra: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    #[serde(default)]
    pub system: Vec<SystemPart>,
    pub messages: Vec<Message>,
    #[serde(default)]
    pub tools: Vec<ToolDef>,
    pub max_tokens: u32,
    #[serde(default)]
    pub options: Options,
}

impl Request {
    /// Puts the request in the order that keeps the provider's cache warm: tools sorted by
    /// name (a set, so order carries no meaning).
    pub fn normalize(&mut self) {
        self.tools.sort_by(|a, b| a.name.cmp(&b.name));
    }
}

/// A fill-in-the-middle request: the text before and after the cursor, for inline completion.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FimRequest {
    pub prefix: String,
    pub suffix: String,
    pub max_tokens: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stop: Vec<String>,
}

/// What an embedding model answers: a vector for each text, in their order. The closer the
/// directions of two, the closer what they say.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Embeddings {
    pub vectors: Vec<Vec<f32>>,
    /// The tokens read, where the service says.
    #[serde(default)]
    pub tokens: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StopReason {
    EndTurn,
    ToolUse,
    /// Cut off: the last block may be incomplete.
    MaxTokens,
    StopSequence,
    /// The model declined; the content is not an answer.
    Refusal,
    /// The provider paused a long turn; send the conversation again to continue.
    PauseTurn,
    Other,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    /// Without those read from or written to the cache, which are counted apart.
    #[serde(default)]
    pub input: u64,
    #[serde(default)]
    pub output: u64,
    #[serde(default)]
    pub cache_read: u64,
    #[serde(default)]
    pub cache_write: u64,
}

impl Usage {
    /// Adds what another response took.
    pub fn add(&mut self, other: &Self) {
        self.input += other.input;
        self.output += other.output;
        self.cache_read += other.cache_read;
        self.cache_write += other.cache_write;
    }

    /// Adds `other` (a later report of the same response replaces fields it gives).
    fn merge(&mut self, other: Self) {
        let pick = |old: u64, new: u64| if new > 0 { new } else { old };
        self.input = pick(self.input, other.input);
        self.output = pick(self.output, other.output);
        self.cache_read = pick(self.cache_read, other.cache_read);
        self.cache_write = pick(self.cache_write, other.cache_write);
    }
}

/// A piece of a streamed answer; `index` numbers the blocks of the message.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Delta {
    /// The answer began; `model` is the one that answers (a fallback may differ).
    Start {
        model: String,
    },
    Text {
        index: u32,
        text: String,
    },
    Thinking {
        index: u32,
        text: String,
    },
    /// The provider's opaque part of a thinking block.
    ThinkingData {
        index: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        signature: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        data: Option<Value>,
    },
    ToolUseStart {
        index: u32,
        id: String,
        name: String,
    },
    /// A piece of a tool call's input JSON.
    ToolInput {
        index: u32,
        json: String,
    },
    BlockEnd {
        index: u32,
    },
    Usage {
        usage: Usage,
    },
    Stop {
        reason: StopReason,
    },
    /// The model `from` declined and `to` goes on from block `index`, which is the provider's
    /// mark of the switch (`provider`, `data`). The reasoning and tool calls before it belong to
    /// the model that declined: they are left out of the answer; its text stays.
    Fallback {
        index: u32,
        from: String,
        to: String,
        provider: String,
        #[serde(default)]
        data: Value,
    },
}

/// A complete answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Response {
    pub message: Message,
    pub stop: StopReason,
    pub usage: Usage,
    pub model: String,
    /// Whether a tool call was cut off and left out.
    #[serde(default)]
    pub dropped_tool_use: bool,
    /// The model that declined before `model` answered, if one did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fell_back_from: Option<String>,
}

#[derive(Debug)]
enum Open {
    Text(String),
    Thinking {
        text: String,
        signature: Option<String>,
        data: Option<Value>,
    },
    Tool {
        id: String,
        name: String,
        json: String,
    },
}

/// Builds the answer from its deltas.
#[derive(Debug, Default)]
pub struct Accumulator {
    blocks: Vec<(u32, Open)>,
    /// Finished blocks; a tool call whose input did not parse is kept as its error until the
    /// stop reason says whether it was cut off.
    done: Vec<(u32, Result<Block>)>,
    model: String,
    usage: Usage,
    stop: Option<StopReason>,
    fell_back_from: Option<String>,
}

impl Accumulator {
    pub fn new() -> Self {
        Self::default()
    }

    fn open(&mut self, index: u32) -> Option<&mut Open> {
        self.blocks
            .iter_mut()
            .find(|(i, _)| *i == index)
            .map(|(_, open)| open)
    }

    /// Takes the next delta. Errors: `ai.stream-invalid` for a delta that does not fit the
    /// block it names.
    pub fn push(&mut self, delta: Delta) -> Result<()> {
        let invalid = |reason: &str| Error::new("ai.stream-invalid").with("reason", reason);
        match delta {
            Delta::Start { model } => self.model = model,
            Delta::Text { index, text } => match self.open(index) {
                Some(Open::Text(buffer)) => buffer.push_str(&text),
                Some(_) => return Err(invalid("text in another kind of block")),
                None => self.blocks.push((index, Open::Text(text))),
            },
            Delta::Thinking { index, text } => match self.open(index) {
                Some(Open::Thinking { text: buffer, .. }) => buffer.push_str(&text),
                Some(_) => return Err(invalid("thinking in another kind of block")),
                None => self.blocks.push((
                    index,
                    Open::Thinking {
                        text,
                        signature: None,
                        data: None,
                    },
                )),
            },
            Delta::ThinkingData {
                index,
                signature,
                data,
            } => match self.open(index) {
                Some(Open::Thinking {
                    signature: s,
                    data: d,
                    ..
                }) => {
                    if signature.is_some() {
                        *s = signature;
                    }
                    if data.is_some() {
                        *d = data;
                    }
                }
                Some(_) => return Err(invalid("thinking data in another kind of block")),
                None => self.blocks.push((
                    index,
                    Open::Thinking {
                        text: String::new(),
                        signature,
                        data,
                    },
                )),
            },
            Delta::ToolUseStart { index, id, name } => {
                if self.open(index).is_some() {
                    return Err(invalid("a tool call in an open block"));
                }
                self.blocks.push((
                    index,
                    Open::Tool {
                        id,
                        name,
                        json: String::new(),
                    },
                ));
            }
            Delta::ToolInput { index, json } => match self.open(index) {
                Some(Open::Tool { json: buffer, .. }) => buffer.push_str(&json),
                _ => return Err(invalid("tool input outside a tool call")),
            },
            Delta::BlockEnd { index } => {
                let Some(at) = self.blocks.iter().position(|(i, _)| *i == index) else {
                    return Ok(());
                };
                let (index, open) = self.blocks.remove(at);
                self.done.push((index, close(open)));
            }
            Delta::Usage { usage } => self.usage.merge(usage),
            Delta::Stop { reason } => self.stop = Some(reason),
            Delta::Fallback {
                index,
                from,
                to,
                provider,
                data,
            } => {
                // Before the mark, only text stays: the declining model's reasoning and calls go.
                self.done.retain(|(i, block)| {
                    *i >= index || matches!(block, Ok(Block::Text { .. } | Block::Opaque { .. }))
                });
                for (i, open) in std::mem::take(&mut self.blocks) {
                    match open {
                        Open::Text(text) if i < index => {
                            self.done.push((i, Ok(Block::Text { text })));
                        }
                        other if i >= index => self.blocks.push((i, other)),
                        _ => {}
                    }
                }
                self.done
                    .push((index, Ok(Block::Opaque { provider, data })));
                self.fell_back_from.get_or_insert(from);
                self.model = to;
            }
        }
        Ok(())
    }

    /// The answer, once the stream ended. Text and thinking left open are kept; a tool call left
    /// open is dropped (its input may be cut off), and so is one whose input does not parse when
    /// the answer was cut off (`max_tokens`). Errors: `ai.stream-invalid` without a stop reason,
    /// `ai.tool-input-invalid` for a tool call whose input is not a JSON object although the
    /// answer was not cut off.
    pub fn finish(mut self) -> Result<Response> {
        let stop = self
            .stop
            .ok_or_else(|| Error::new("ai.stream-invalid").with("reason", "no stop reason"))?;
        let mut dropped = false;
        for (index, open) in std::mem::take(&mut self.blocks) {
            match open {
                Open::Tool { .. } => dropped = true,
                other => self.done.push((index, close(other))),
            }
        }
        self.done.sort_by_key(|(index, _)| *index);
        let mut content = Vec::new();
        for (_, block) in self.done {
            match block {
                Ok(Block::Text { text }) if text.is_empty() => {}
                Ok(block) => content.push(block),
                Err(_) if stop == StopReason::MaxTokens => dropped = true,
                Err(error) => return Err(error),
            }
        }
        Ok(Response {
            message: Message {
                role: Role::Assistant,
                content,
            },
            stop,
            usage: self.usage,
            model: self.model,
            dropped_tool_use: dropped,
            fell_back_from: self.fell_back_from,
        })
    }
}

fn close(open: Open) -> Result<Block> {
    Ok(match open {
        Open::Text(text) => Block::Text { text },
        Open::Thinking {
            text,
            signature,
            data,
        } => Block::Thinking {
            text,
            signature,
            data,
        },
        Open::Tool { id, name, json } => {
            let input = if json.trim().is_empty() {
                Value::Object(serde_json::Map::new())
            } else {
                serde_json::from_str::<Value>(&json).map_err(|e| {
                    Error::new("ai.tool-input-invalid")
                        .with("tool", name.as_str())
                        .with("reason", e.to_string())
                })?
            };
            if !input.is_object() {
                return Err(Error::new("ai.tool-input-invalid")
                    .with("tool", name.as_str())
                    .with("reason", "not an object"));
            }
            Block::ToolUse { id, name, input }
        }
    })
}

#[cfg(test)]
#[path = "model_test.rs"]
mod tests;
