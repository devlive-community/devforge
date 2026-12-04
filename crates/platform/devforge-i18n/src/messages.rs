//! Message files: JSON objects of key → text, optionally nested (`{"a": {"b": "x"}}` is key
//! `a.b`).

use std::collections::{BTreeMap, BTreeSet};

use devforge_base::{Error, Result};
use serde_json::Value;

pub type Messages = BTreeMap<String, String>;

pub fn parse_messages(text: &str) -> Result<Messages> {
    let value: Value = serde_json::from_str(text)
        .map_err(|err| Error::new("i18n.messages.invalid").with("reason", err.to_string()))?;
    let Value::Object(root) = value else {
        return Err(Error::new("i18n.messages.not-an-object"));
    };
    let mut messages = Messages::new();
    let mut stack: Vec<(String, serde_json::Map<String, Value>)> = vec![(String::new(), root)];
    while let Some((prefix, object)) = stack.pop() {
        for (key, value) in object {
            let full = if prefix.is_empty() {
                key
            } else {
                format!("{prefix}.{key}")
            };
            match value {
                Value::String(text) => {
                    messages.insert(full, text);
                }
                Value::Object(nested) => stack.push((full, nested)),
                _ => return Err(Error::new("i18n.messages.not-text").with("key", full)),
            }
        }
    }
    Ok(messages)
}

/// Names of the top-level arguments of an ICU message: `{name}`, `{count, plural, …}`.
/// Quoted text (`'{'`) is skipped.
pub fn placeholders(message: &str) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let mut depth = 0_usize;
    let mut quoted = false;
    let mut current: Option<String> = None;
    for c in message.chars() {
        if c == '\'' {
            quoted = !quoted;
            continue;
        }
        if quoted {
            continue;
        }
        match c {
            '{' => {
                depth += 1;
                if depth == 1 {
                    current = Some(String::new());
                }
            }
            '}' => {
                if depth == 1
                    && let Some(name) = current.take()
                {
                    let name = name.trim();
                    if !name.is_empty() {
                        names.insert(name.to_string());
                    }
                }
                depth = depth.saturating_sub(1);
            }
            ',' if depth == 1 => {
                if let Some(name) = current.take() {
                    let name = name.trim();
                    if !name.is_empty() {
                        names.insert(name.to_string());
                    }
                }
            }
            _ if depth == 1 => {
                if let Some(name) = current.as_mut() {
                    name.push(c);
                }
            }
            _ => {}
        }
    }
    names
}
