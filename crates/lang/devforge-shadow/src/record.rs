//! One comparison: what the provider used and the one shadowing it answered.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

/// The category of two answers that agree.
pub const SAME: &str = "same";

/// What two providers of a capability answered for the same question.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    /// When, in milliseconds since the Unix epoch.
    pub at: u64,
    /// `completion`, `hover`, `definition`…
    pub capability: String,
    /// The language of the file, as its servers name it (`java`).
    pub language: String,
    /// The provider whose answer was used, and the one asked beside it.
    pub used: String,
    pub other: String,
    /// The file's [`fingerprint`].
    pub file: String,
    /// How the answers differ: [`category`].
    pub category: String,
    /// The answers, summed up by the capability; `{"error": code}` for one that failed.
    pub used_answer: Value,
    pub other_answer: Value,
}

impl Record {
    /// Whether the two answers agree.
    pub fn same(&self) -> bool {
        self.category == SAME
    }
}

/// A file's text named without its path: the first 16 hex digits of its SHA-256.
pub fn fingerprint(text: &str) -> String {
    let digest = Sha256::digest(text.as_bytes());
    digest[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn is_empty(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) => text.trim().is_empty(),
        Value::Array(items) => items.is_empty(),
        Value::Object(fields) => fields.is_empty(),
        _ => false,
    }
}

/// How the answer of the provider shadowing (`other`) differs from the one used:
///
/// - [`SAME`] when they are equal;
/// - `failed:<code>` when the other failed (`{"error": code}`);
/// - `other-empty` when it answered nothing;
/// - for lists: `other-fewer` (all it gave was in the used answer), `other-more` (it gave all
///   of it and more), `overlap` (some of both), `disjoint` (nothing in common);
/// - `different` otherwise.
pub fn category(used: &Value, other: &Value) -> String {
    if used == other {
        return SAME.to_string();
    }
    if let Some(code) = other.get("error").and_then(Value::as_str) {
        return format!("failed:{code}");
    }
    if is_empty(other) {
        return "other-empty".to_string();
    }
    let (Value::Array(used), Value::Array(other)) = (used, other) else {
        return "different".to_string();
    };
    let contains = |list: &[Value], item: &Value| list.contains(item);
    let shared = other.iter().filter(|item| contains(used, item)).count();
    let kind = if shared == 0 {
        "disjoint"
    } else if shared == other.len() {
        "other-fewer"
    } else if used.iter().all(|item| contains(other, item)) {
        "other-more"
    } else {
        "overlap"
    };
    kind.to_string()
}

#[cfg(test)]
#[path = "record_test.rs"]
mod tests;
