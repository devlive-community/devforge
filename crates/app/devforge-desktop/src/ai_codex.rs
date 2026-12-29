//! What the app server of Codex says, told the way the Agent Client Protocol does, so the
//! window shows every agent alike.

use serde_json::{Value, json};

use crate::ai_acp::Done;
use crate::ai_claude::shortened;

fn status(value: &Value) -> &'static str {
    match value.as_str() {
        Some("completed") => "completed",
        Some("failed" | "declined") => "failed",
        _ => "in_progress",
    }
}

fn text(update: &str, text: &str) -> Value {
    json!({ "sessionUpdate": update, "content": { "type": "text", "text": text } })
}

/// The files item `item` changes, as Codex names them.
pub fn edited(item: &Value) -> Vec<&str> {
    let changes = (item["type"] == "fileChange").then(|| item["changes"].as_array());
    let changes = changes.flatten().into_iter().flatten();
    changes
        .filter_map(|change| change["path"].as_str())
        .collect()
}

/// The call that `item` is, if it is one.
fn call(item: &Value) -> Option<Value> {
    let (kind, title, output) = match item["type"].as_str()? {
        "commandExecution" => (
            "execute",
            item["command"].as_str()?.to_string(),
            item["aggregatedOutput"].as_str(),
        ),
        "fileChange" => ("edit", edited(item).join(", "), None),
        "mcpToolCall" => (
            "other",
            format!(
                "{}: {}",
                item["server"].as_str().unwrap_or_default(),
                item["tool"].as_str().unwrap_or_default()
            ),
            item["error"]["message"].as_str(),
        ),
        "webSearch" => ("search", item["query"].as_str()?.to_string(), None),
        _ => return None,
    };
    let content: Vec<Value> = output
        .filter(|output| !output.is_empty())
        .map(|output| {
            json!({ "type": "content", "content": { "type": "text", "text": shortened(output) } })
        })
        .into_iter()
        .collect();
    Some(json!({
        "sessionUpdate": "tool_call",
        "toolCallId": item["id"],
        "title": title,
        "kind": kind,
        "status": status(&item["status"]),
        "content": content,
    }))
}

/// The `session/update` that says what notification `method` does.
pub fn update(method: &str, params: &Value) -> Option<Value> {
    match method {
        "item/agentMessage/delta" => {
            let mut said = text("agent_message_chunk", params["delta"].as_str()?);
            said["messageId"] = params["itemId"].clone();
            Some(said)
        }
        "item/reasoning/summaryTextDelta" => {
            Some(text("agent_thought_chunk", params["delta"].as_str()?))
        }
        "item/started" => call(&params["item"]),
        "item/completed" => {
            let mut call = call(&params["item"])?;
            // One without a state of its own, such as a search, is over.
            if params["item"]["status"].is_null() {
                call["status"] = "completed".into();
            }
            Some(call)
        }
        "turn/plan/updated" => {
            let steps = params["plan"].as_array()?.iter();
            let entries: Vec<Value> = steps
                .map(|step| {
                    let state = match step["status"].as_str() {
                        Some("inProgress") => "in_progress",
                        Some("completed") => "completed",
                        _ => "pending",
                    };
                    json!({ "content": step["step"], "status": state, "priority": "medium" })
                })
                .collect();
            Some(json!({ "sessionUpdate": "plan", "entries": entries }))
        }
        _ => None,
    }
}

/// How turn `turn` ended.
pub fn done(turn: &Value) -> Done {
    match turn["status"].as_str() {
        Some("failed") => Done::Failed(
            turn["error"]["message"]
                .as_str()
                .unwrap_or("failed")
                .to_string(),
        ),
        Some("interrupted") => Done::Stopped("cancelled"),
        _ => Done::Stopped("end_turn"),
    }
}

#[cfg(test)]
#[path = "ai_codex_test.rs"]
mod tests;
