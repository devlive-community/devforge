//! Code suggested at the cursor: the text before and after it, filled in by the completion
//! model of the user's AI settings (`ai/complete`, which applies their policy and logs it).
//!
//! It asks only where a suggestion fits: not in the middle of a word or before other code on
//! the line. In the middle of a line it writes the rest of that line; on an empty line it may
//! write a few lines, up to a blank one.

use std::path::PathBuf;
use std::time::Duration;

use devforge_base::{Error, Result};
use devforge_process_sdk::{AiComplete, Cx, Plugin};
use serde::Deserialize;
use serde_json::{Value, json};

/// How long the model may take: a suggestion later than this is no longer wanted.
const TIMEOUT: Duration = Duration::from_secs(8);
const LINE_TOKENS: u32 = 96;
const BLOCK_TOKENS: u32 = 256;

/// How to ask at a place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ask {
    pub max_tokens: u32,
    pub stop: Vec<String>,
}

/// The text of the cursor's line after it.
fn rest_of_line(suffix: &str) -> &str {
    suffix
        .split('\n')
        .next()
        .unwrap_or("")
        .trim_end_matches('\r')
}

/// How to ask at the end of `prefix`, before `suffix`; `None` where no suggestion fits.
pub fn ask_at(prefix: &str, suffix: &str) -> Option<Ask> {
    let rest = rest_of_line(suffix).trim();
    // Only closing signs may follow on the line: anything else is code the user is editing.
    if rest
        .chars()
        .any(|c| !matches!(c, ')' | ']' | '}' | '>' | ';' | ',' | '"' | '\'' | '`'))
    {
        return None;
    }
    let line = prefix.rsplit('\n').next().unwrap_or("");
    if line
        .chars()
        .last()
        .is_some_and(|c| c.is_alphanumeric() || c == '_')
        && suffix
            .chars()
            .next()
            .is_some_and(|c| c.is_alphanumeric() || c == '_')
    {
        return None;
    }
    if line.trim().is_empty() {
        // An empty line: a few lines, up to a blank one.
        Some(Ask {
            max_tokens: BLOCK_TOKENS,
            stop: vec!["\n\n".into()],
        })
    } else {
        Some(Ask {
            max_tokens: LINE_TOKENS,
            stop: vec!["\n".into()],
        })
    }
}

/// The model's `text` as a suggestion before `suffix`: without trailing spaces, and without
/// the closing signs the line already has after the cursor. `None` when nothing is left.
pub fn tidy(text: &str, suffix: &str) -> Option<String> {
    let mut text = text.trim_end().to_string();
    let rest = rest_of_line(suffix).trim();
    if !rest.is_empty() && text.ends_with(rest) {
        text.truncate(text.len() - rest.len());
        text.truncate(text.trim_end().len());
    }
    (!text.trim().is_empty()).then_some(text)
}

#[derive(Debug, Deserialize)]
struct CompleteArgs {
    path: PathBuf,
    #[serde(default)]
    workspace: Option<PathBuf>,
    prefix: String,
    suffix: String,
}

/// The plugin, which keeps nothing between calls.
#[derive(Debug, Default)]
pub struct CompletionPlugin;

impl Plugin for CompletionPlugin {
    fn call_extension(
        &self,
        cx: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        if (implementation, method) != ("inline", "complete") {
            return Err(Error::new("plugin.extension.unsupported")
                .with("implementation", implementation)
                .with("method", method));
        }
        let args: CompleteArgs = serde_json::from_value(args)
            .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))?;
        let Some(ask) = ask_at(&args.prefix, &args.suffix) else {
            return Ok(json!({ "items": [] }));
        };
        let request = AiComplete {
            workspace: args.workspace,
            path: args.path,
            prefix: args.prefix,
            suffix: args.suffix.clone(),
            max_tokens: Some(ask.max_tokens),
            stop: ask.stop,
            ..AiComplete::default()
        };
        let text = cx.host().ai_complete(&request, TIMEOUT)?;
        let items: Vec<Value> = text
            .and_then(|text| tidy(&text, &args.suffix))
            .map(|text| json!({ "text": text }))
            .into_iter()
            .collect();
        Ok(json!({ "items": items }))
    }
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
