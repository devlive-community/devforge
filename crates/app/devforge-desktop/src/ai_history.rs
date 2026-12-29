//! The earlier conversations of agents installed on this computer, read only while the setting
//! `ai.agentHistory` is on: they are another program's data.
//!
//! Codex and agents of the Agent Client Protocol are asked for theirs (`ai_acp.rs`). Claude Code
//! keeps each in a file of JSON lines, in a folder named after the project's path; this reads
//! those.

use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::Serialize;
use serde_json::{Value, json};

pub const SETTING: &str = "ai.agentHistory";
/// How many conversations are listed.
pub const LISTED: usize = 50;
/// How many of the last things said and done are shown.
const SHOWN: usize = 400;
/// How much of a file's start and end is read for its title.
const PART: u64 = 128 * 1024;
const TITLE: usize = 80;

/// An earlier conversation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Talk {
    pub id: String,
    pub title: String,
    /// When something was last said: milliseconds since 1970 or a date in ISO 8601, null when
    /// it is not known.
    pub updated: Value,
}

/// The first line of `text`, short enough for a list.
pub fn title_of(text: &str) -> String {
    let line = text.trim().lines().next().unwrap_or_default().trim();
    match line.char_indices().nth(TITLE) {
        Some((at, _)) => format!("{}…", &line[..at]),
        None => line.to_string(),
    }
}

/// Where Claude Code keeps the conversations of `workspace`.
pub fn claude_folder(workspace: &Path) -> Option<PathBuf> {
    let own = std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from);
    let base = own.or_else(|| Some(std::env::home_dir()?.join(".claude")))?;
    Some(base.join("projects").join(folder_name(workspace)))
}

fn folder_name(workspace: &Path) -> String {
    let path = workspace.to_string_lossy();
    path.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

/// Whether `id` can be the name of a conversation's file, and not a way to another one.
pub fn is_id(id: &str) -> bool {
    !id.is_empty()
        && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        && !id.starts_with('-')
}

/// What the user said in `line`, not what the program added for them.
fn said(line: &Value) -> Option<String> {
    let added = ["isMeta", "isSidechain", "isCompactSummary"];
    if line["type"] != "user" || added.iter().any(|key| line[*key] == true) {
        return None;
    }
    let text = match &line["message"]["content"] {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => {
            let texts: Vec<&str> = blocks
                .iter()
                .filter(|block| block["type"] == "text")
                .filter_map(|block| block["text"].as_str())
                .collect();
            texts.join("\n")
        }
        _ => return None,
    };
    // Its own commands and notes are in tags.
    (!text.trim().is_empty() && !text.trim_start().starts_with('<')).then_some(text)
}

fn claude_title(file: &Path) -> Option<String> {
    let mut open = File::open(file).ok()?;
    let mut end = Vec::new();
    let size = open.metadata().ok()?.len();
    open.seek(SeekFrom::Start(size.saturating_sub(PART))).ok()?;
    open.by_ref().take(PART).read_to_end(&mut end).ok()?;
    let end = String::from_utf8_lossy(&end);
    let named = end
        .lines()
        .rev()
        .filter(|line| line.contains("-title\""))
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find_map(|line| {
            let title = line["customTitle"].as_str().or(line["aiTitle"].as_str())?;
            Some(title_of(title))
        });
    if named.is_some() {
        return named;
    }
    open.seek(SeekFrom::Start(0)).ok()?;
    BufReader::new(open.take(PART))
        .lines()
        .map_while(Result::ok)
        .filter_map(|line| serde_json::from_str::<Value>(&line).ok())
        .find_map(|line| said(&line))
        .map(|text| title_of(&text))
}

/// The conversations in `folder`, the latest first.
pub fn claude_talks(folder: &Path) -> Vec<Talk> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut files: Vec<(u64, PathBuf)> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|end| end == "jsonl"))
        .filter_map(|path| {
            let changed = path.metadata().ok()?.modified().ok()?;
            let since = changed.duration_since(UNIX_EPOCH).ok()?.as_millis();
            Some((u64::try_from(since).ok()?, path))
        })
        .collect();
    files.sort_by(|a, b| b.cmp(a));
    files
        .into_iter()
        .take(LISTED)
        .filter_map(|(updated, path)| {
            Some(Talk {
                id: path.file_stem()?.to_string_lossy().into_owned(),
                title: claude_title(&path)?,
                updated: updated.into(),
            })
        })
        .collect()
}

/// The `session/update`s that tell the end of conversation `id` in `folder`.
pub fn claude_updates(folder: &Path, id: &str) -> Vec<Value> {
    let Ok(file) = File::open(folder.join(format!("{id}.jsonl"))) else {
        return Vec::new();
    };
    let mut told = std::collections::VecDeque::new();
    for line in BufReader::new(file).lines().map_while(Result::ok) {
        // Most of a long file is other records, which are not worth taking apart.
        if !line.contains("\"type\":\"user\"") && !line.contains("\"type\":\"assistant\"") {
            continue;
        }
        let Ok(mut line) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if line["isSidechain"] == true
            || !matches!(line["type"].as_str(), Some("user" | "assistant"))
        {
            continue;
        }
        if let Some(text) = said(&line) {
            told.push_back(json!({
                "sessionUpdate": "user_message_chunk", "content": { "type": "text", "text": text }
            }));
        }
        let texts = line["message"]["content"].as_array().into_iter().flatten();
        if line["type"] == "assistant" {
            for block in texts.filter(|block| block["type"] == "text") {
                told.push_back(json!({
                    "sessionUpdate": "agent_message_chunk",
                    "messageId": line["uuid"],
                    "content": { "type": "text", "text": block["text"] },
                }));
            }
        }
        // Its texts are told; what is left are calls and what they gave.
        line["message"]["model"] = Value::Null;
        line["parent_tool_use_id"] = Value::Null;
        told.extend(crate::ai_claude::updates(&line));
        while told.len() > SHOWN {
            told.pop_front();
        }
    }
    told.into()
}

/// The conversations in Codex's answer to `thread/list`.
pub fn codex_talks(answer: &Value) -> Vec<Talk> {
    let threads = answer["data"].as_array().into_iter().flatten();
    threads
        .filter_map(|thread| {
            let named = thread["name"].as_str().filter(|name| !name.is_empty());
            Some(Talk {
                id: thread["id"].as_str()?.to_string(),
                title: title_of(named.or(thread["preview"].as_str())?),
                updated: thread["updatedAt"].as_u64().map(|at| at * 1000).into(),
            })
        })
        .filter(|talk| !talk.title.is_empty())
        .collect()
}

/// The `session/update`s that tell the end of Codex's `thread`.
pub fn codex_updates(thread: &Value) -> Vec<Value> {
    let turns = thread["turns"].as_array().into_iter().flatten();
    let items = turns.flat_map(|turn| turn["items"].as_array().into_iter().flatten());
    let mut told: Vec<Value> = items
        .filter_map(|item| {
            let (update, text) = match item["type"].as_str()? {
                "userMessage" => {
                    let parts = item["content"].as_array()?.iter();
                    let texts: Vec<&str> = parts.filter_map(|part| part["text"].as_str()).collect();
                    ("user_message_chunk", texts.join("\n"))
                }
                "agentMessage" => ("agent_message_chunk", item["text"].as_str()?.to_string()),
                _ => return crate::ai_codex::update("item/completed", &json!({ "item": item })),
            };
            Some(json!({
                "sessionUpdate": update,
                "messageId": item["id"],
                "content": { "type": "text", "text": text },
            }))
        })
        .collect();
    told.split_off(told.len().saturating_sub(SHOWN))
}

/// The conversations in an answer to the Agent Client Protocol's `session/list`.
pub fn acp_talks(answer: &Value) -> Vec<Talk> {
    let sessions = answer["sessions"].as_array().into_iter().flatten();
    sessions
        .take(LISTED)
        .filter_map(|session| {
            let id = session["sessionId"].as_str()?;
            Some(Talk {
                id: id.to_string(),
                title: title_of(session["title"].as_str().unwrap_or(id)),
                updated: session["updatedAt"].clone(),
            })
        })
        .collect()
}

#[cfg(test)]
#[path = "ai_history_test.rs"]
mod tests;
