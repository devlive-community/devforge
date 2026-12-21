//! What a request tells the model about the code: pieces of context from mentions (`@file`…),
//! the editor (selection, cursor), plugins and history, cut to what the model has room for.
//!
//! Pieces are kept by priority (mentioned, then what is in focus, then what is related, then
//! what is recent) and weight within it; a mentioned or focused piece that does not fit whole is
//! cut at a line, the rest are left out and reported so the UI can show them.

use serde::{Deserialize, Serialize};

/// How much a piece matters, from the least.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum Priority {
    /// Edited or opened lately.
    Recent,
    /// Found by meaning or by references.
    #[default]
    Related,
    /// The selection, the code at the cursor.
    Focus,
    /// Asked for with a mention.
    Mentioned,
}

/// Where a piece comes from: a file (relative to the workspace) and its lines (from 1, both
/// included).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Origin {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lines: Option<(u32, u32)>,
}

impl Origin {
    /// `path` or `path:first-last`, as the audit log keeps it.
    pub fn label(&self) -> String {
        match self.lines {
            Some((first, last)) => format!("{}:{first}-{last}", self.path),
            None => self.path.clone(),
        }
    }
}

/// A piece of context.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextItem {
    /// `file`, `folder`, `symbol`, `selection`, `problems`… or a plugin's kind.
    pub kind: String,
    pub title: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<Origin>,
    #[serde(default)]
    pub priority: Priority,
    /// Order within a priority, the higher first.
    #[serde(default = "one")]
    pub weight: f32,
    /// Whether the text was cut to fit.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub truncated: bool,
}

fn one() -> f32 {
    1.0
}

/// A piece left out, as the UI lists it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Dropped {
    pub kind: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<Origin>,
    pub tokens: u64,
}

/// The pieces that fit, and those that did not.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Budgeted {
    pub items: Vec<ContextItem>,
    pub dropped: Vec<Dropped>,
    /// What the kept pieces take, estimated.
    pub tokens: u64,
}

/// The tokens `text` takes, estimated without the model's tokenizer: about four characters of
/// ASCII to a token, one for anything wider (CJK above all), never less than the text's words.
pub fn estimate_tokens(text: &str) -> u64 {
    let (mut ascii, mut wide) = (0u64, 0u64);
    for c in text.chars() {
        if c.is_ascii() {
            ascii += 1;
        } else {
            wide += 1;
        }
    }
    ascii.div_ceil(4) + wide
}

/// What wraps a piece when it is rendered, estimated.
const FRAME_TOKENS: u64 = 24;
/// Below this, a cut piece says too little to be worth sending.
const MIN_CUT_TOKENS: u64 = 256;

fn cost(item: &ContextItem) -> u64 {
    estimate_tokens(&item.text) + estimate_tokens(&item.title) + FRAME_TOKENS
}

/// `text` cut at a line to about `tokens`.
fn cut(text: &str, tokens: u64) -> String {
    let mut used = 0;
    let mut end = 0;
    for line in text.split_inclusive('\n') {
        let next = estimate_tokens(line);
        if used + next > tokens {
            break;
        }
        used += next;
        end += line.len();
    }
    text[..end].to_string()
}

/// The pieces of `items` that fit in `limit` tokens.
pub fn budget(mut items: Vec<ContextItem>, limit: u64) -> Budgeted {
    items.sort_by(|a, b| {
        b.priority
            .cmp(&a.priority)
            .then(b.weight.total_cmp(&a.weight))
    });
    let mut out = Budgeted::default();
    for mut item in items {
        let tokens = cost(&item);
        let room = limit.saturating_sub(out.tokens);
        if tokens <= room {
            out.tokens += tokens;
            out.items.push(item);
            continue;
        }
        let text_room = room.saturating_sub(FRAME_TOKENS + estimate_tokens(&item.title));
        if item.priority >= Priority::Focus && text_room >= MIN_CUT_TOKENS {
            item.text = cut(&item.text, text_room);
            if !item.text.is_empty() {
                item.truncated = true;
                out.tokens += cost(&item);
                out.items.push(item);
                continue;
            }
        }
        out.dropped.push(Dropped {
            kind: item.kind,
            title: item.title,
            origin: item.origin,
            tokens,
        });
    }
    out
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
}

/// The pieces as the text sent with a request: each in a `<context>` element naming its kind,
/// title and origin.
pub fn render(items: &[ContextItem]) -> String {
    let mut out = String::new();
    for item in items {
        out.push_str(&format!(
            "<context kind=\"{}\" title=\"{}\"",
            escape(&item.kind),
            escape(&item.title)
        ));
        if let Some(origin) = &item.origin {
            out.push_str(&format!(" path=\"{}\"", escape(&origin.path)));
            if let Some((first, last)) = origin.lines {
                out.push_str(&format!(" lines=\"{first}-{last}\""));
            }
        }
        if item.truncated {
            out.push_str(" truncated=\"true\"");
        }
        out.push_str(">\n");
        out.push_str(&item.text);
        if !item.text.ends_with('\n') {
            out.push('\n');
        }
        out.push_str("</context>\n");
    }
    out
}

#[cfg(test)]
#[path = "context_test.rs"]
mod tests;
