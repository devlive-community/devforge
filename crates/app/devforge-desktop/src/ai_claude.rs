//! What Claude Code says in its lines of JSON (`--output-format stream-json`), told the way the
//! Agent Client Protocol does, so the window shows every agent alike.

use serde_json::{Value, json};

use crate::ai_acp::Done;

/// Questions with choices are left out: the program would have the IDE draw them.
pub const ARGUMENTS: &[&str] = &[
    "-p",
    "--input-format",
    "stream-json",
    "--output-format",
    "stream-json",
    "--verbose",
    "--include-partial-messages",
    "--permission-prompt-tool",
    "stdio",
    "--disallowedTools",
    "AskUserQuestion",
];
/// Only reads and plans, where the AI policy lets no agent edit.
pub const NO_EDITS: &[&str] = &["--permission-mode", "plan"];

const SHOWN: usize = 4000;

/// The start of `text`, for showing.
pub fn shortened(text: &str) -> String {
    match text.char_indices().nth(SHOWN) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_string(),
    }
}

fn content(text: &str) -> Value {
    json!([{ "type": "content", "content": { "type": "text", "text": shortened(text) } }])
}

/// The file a call of tool `name` changes.
pub fn edited<'a>(name: &str, input: &'a Value) -> Option<&'a str> {
    match name {
        "Edit" | "MultiEdit" | "Write" => input["file_path"].as_str(),
        "NotebookEdit" => input["notebook_path"].as_str(),
        _ => None,
    }
}

/// What a call of tool `name` is called.
pub fn title(name: &str, input: &Value) -> String {
    let about = [
        "command",
        "file_path",
        "notebook_path",
        "pattern",
        "url",
        "query",
        "path",
        "description",
    ]
    .iter()
    .find_map(|key| input[*key].as_str());
    match about {
        Some(about) => format!("{name}: {}", about.lines().next().unwrap_or_default()),
        None => name.to_string(),
    }
}

fn kind(name: &str) -> &'static str {
    match name {
        "Read" => "read",
        "Edit" | "MultiEdit" | "Write" | "NotebookEdit" => "edit",
        "Grep" | "Glob" | "WebSearch" => "search",
        "Bash" => "execute",
        "WebFetch" => "fetch",
        _ => "other",
    }
}

/// The `session/update`s that say what `message` does.
pub fn updates(message: &Value) -> Vec<Value> {
    // What a sub-agent says is its own; its call and its answer show.
    if !message["parent_tool_use_id"].is_null() {
        return Vec::new();
    }
    let blocks = message["message"]["content"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    match message["type"].as_str() {
        Some("stream_event") => {
            let delta = &message["event"]["delta"];
            let (said, text) = match delta["type"].as_str() {
                Some("text_delta") => ("agent_message_chunk", &delta["text"]),
                Some("thinking_delta") => ("agent_thought_chunk", &delta["thinking"]),
                _ => return Vec::new(),
            };
            match text.as_str().filter(|text| !text.is_empty()) {
                Some(text) => vec![json!({
                    "sessionUpdate": said, "content": { "type": "text", "text": text }
                })],
                None => Vec::new(),
            }
        }
        Some("assistant") => blocks
            .iter()
            .filter_map(|block| match block["type"].as_str()? {
                // The model's own text came in pieces before; the program's did not.
                "text" if message["message"]["model"] == "<synthetic>" => Some(json!({
                    "sessionUpdate": "agent_message_chunk", "content": block
                })),
                "tool_use" if block["name"] == "TodoWrite" => {
                    let todos = block["input"]["todos"].as_array()?;
                    Some(json!({ "sessionUpdate": "plan", "entries": todos }))
                }
                "tool_use" => {
                    let name = block["name"].as_str().unwrap_or_default();
                    Some(json!({
                        "sessionUpdate": "tool_call",
                        "toolCallId": block["id"],
                        "title": title(name, &block["input"]),
                        "kind": kind(name),
                        "status": "in_progress",
                    }))
                }
                _ => None,
            })
            .collect(),
        Some("user") => results(message)
            .map(|(id, failed, text)| {
                json!({
                    "sessionUpdate": "tool_call_update",
                    "toolCallId": id,
                    "status": if failed { "failed" } else { "completed" },
                    "content": content(&text),
                })
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// The calls the agent makes in `message`: their ids, tools and inputs.
pub fn calls(message: &Value) -> impl Iterator<Item = (&str, &str, &Value)> {
    let blocks = (message["type"] == "assistant").then(|| message["message"]["content"].as_array());
    blocks.flatten().into_iter().flatten().filter_map(|block| {
        (block["type"] == "tool_use").then_some(())?;
        Some((
            block["id"].as_str()?,
            block["name"].as_str()?,
            &block["input"],
        ))
    })
}

/// The calls that ended in `message`: their ids, whether they failed, and what they gave.
pub fn results(message: &Value) -> impl Iterator<Item = (&str, bool, String)> {
    let blocks = (message["type"] == "user").then(|| message["message"]["content"].as_array());
    blocks.flatten().into_iter().flatten().filter_map(|block| {
        (block["type"] == "tool_result").then_some(())?;
        let text = match &block["content"] {
            Value::String(text) => text.clone(),
            Value::Array(parts) => {
                let texts: Vec<&str> = parts.iter().filter_map(|p| p["text"].as_str()).collect();
                texts.join("\n")
            }
            _ => String::new(),
        };
        let failed = block["is_error"].as_bool().unwrap_or(false);
        Some((block["tool_use_id"].as_str()?, failed, text))
    })
}

/// How a turn ended, if `message` ends one.
pub fn done(message: &Value) -> Option<Done> {
    (message["type"] == "result").then_some(())?;
    if message["subtype"] == "error_max_turns" {
        return Some(Done::Stopped("max_turn_requests"));
    }
    if message["is_error"].as_bool().unwrap_or(false) || message["subtype"] != "success" {
        let said = message["result"].as_str().map(ToString::to_string);
        let errors = message["errors"].as_array().map(|errors| {
            let texts: Vec<&str> = errors.iter().filter_map(Value::as_str).collect();
            texts.join("\n")
        });
        let kind = message["subtype"].as_str().unwrap_or("error").to_string();
        return Some(Done::Failed(said.or(errors).unwrap_or(kind)));
    }
    Some(Done::Stopped("end_turn"))
}

#[cfg(test)]
#[path = "ai_claude_test.rs"]
mod tests;
