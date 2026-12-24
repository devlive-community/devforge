//! The Spelling plugin's code: words in comments and prose that the dictionary does not have.
//!
//! The file checker `spelling` reads a file as saved (see [`words`]) and answers a finding for
//! each such word. Show Fixes at one offers near words of the [`dictionary`], and to keep the
//! word: it is added to the setting `words`.

pub mod dictionary;
pub mod words;

use std::collections::HashSet;
use std::ops::Range;
use std::path::Path;

use devforge_base::{Error, Result};
use devforge_process_sdk::{Cx, Host, Plugin, SETTINGS_CHANGED};
use serde_json::{Value, json};

/// The largest file checked, in bytes.
const LARGEST: usize = 1024 * 1024;
/// The most words marked in a file: with more it is hardly English.
const MOST: usize = 200;
/// The plugin's settings.
const ENABLED: &str = "spelling.enabled";
const OWN_WORDS: &str = "spelling.words";
/// The fix that keeps the word.
const ADD: &str = "add";

/// The Spelling plugin as the IDE runs it.
#[derive(Debug, Clone, Copy, Default)]
pub struct SpellingPlugin;

/// What the user chose; `None` when nothing is to be checked.
fn own_words(host: &Host) -> Result<Option<Vec<String>>> {
    let settings = host.settings(&[ENABLED, OWN_WORDS])?;
    if settings.get(ENABLED) == Some(&Value::Bool(false)) {
        return Ok(None);
    }
    let words = settings.get(OWN_WORDS).and_then(Value::as_array);
    Ok(Some(
        words
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect(),
    ))
}

/// The words of `text` neither the dictionary nor the user has.
fn unknown(path: &Path, text: &str, own: &[String]) -> Vec<Range<usize>> {
    if text.len() > LARGEST {
        return Vec::new();
    }
    let own: HashSet<String> = own.iter().map(|word| word.to_lowercase()).collect();
    words::misspelled(path, text, &|word| {
        own.contains(word) || dictionary::has(word)
    })
}

/// The findings of `words` in `text`, by line and column from 1.
pub fn findings(text: &str, words: &[Range<usize>]) -> Vec<Value> {
    let (mut line, mut seen) = (1, 0);
    words
        .iter()
        .take(MOST)
        .map(|word| {
            line += text[seen..word.start].matches('\n').count();
            seen = word.start;
            let start = text[..word.start].rfind('\n').map_or(0, |n| n + 1);
            let shown = &text[word.clone()];
            json!({
                "line": line,
                "column": text[start..word.start].chars().count() + 1,
                "length": shown.chars().count(),
                "severity": "info",
                "key": "finding.unknown",
                "params": { "word": shown },
            })
        })
        .collect()
}

/// `word` with a capital first when `like` has one.
fn in_case_of(like: &str, word: &str) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(first) if like.starts_with(char::is_uppercase) => {
            first.to_uppercase().chain(chars).collect()
        }
        _ => word.to_string(),
    }
}

/// The fixes for the misspelled `word`.
pub fn fixes(word: &str) -> Value {
    let mut fixes: Vec<Value> = dictionary::suggestions(&word.to_lowercase())
        .iter()
        .map(|near| in_case_of(word, near))
        .map(|near| {
            json!({ "id": format!("use:{near}"), "title": "fix.replace", "params": { "word": near } })
        })
        .collect();
    fixes.push(json!({ "id": ADD, "title": "fix.add", "params": { "word": word } }));
    json!({ "fixes": fixes })
}

impl SpellingPlugin {
    fn check(host: &Host, path: &Path) -> Result<Value> {
        let Some(own) = own_words(host)? else {
            return Ok(Value::Null);
        };
        // A file that is gone or no text has no words.
        let Ok(text) = std::fs::read_to_string(path) else {
            return Ok(Value::Null);
        };
        let words = unknown(path, &text, &own);
        Ok(json!({ "findings": findings(&text, &words) }))
    }

    /// The fixes at a place, or the change of the one chosen.
    fn fix(host: &Host, args: &Value) -> Result<Value> {
        let Some(mut own) = own_words(host)? else {
            return Ok(Value::Null);
        };
        let text = args["text"].as_str().unwrap_or_default();
        let path = Path::new(args["path"].as_str().unwrap_or_default());
        let offset = args["offset"]
            .as_u64()
            .and_then(|offset| usize::try_from(offset).ok())
            .unwrap_or_default();
        let Some(place) = unknown(path, text, &own)
            .into_iter()
            .find(|word| (word.start..=word.end).contains(&offset))
        else {
            return Ok(Value::Null);
        };
        let word = &text[place.clone()];
        let Some(fix) = args["fix"].as_str() else {
            return Ok(fixes(word));
        };
        if fix == ADD {
            own.push(word.to_lowercase());
            host.set_setting(OWN_WORDS, json!(own))?;
            return Ok(json!({
                "title": "fix.add", "titleParams": { "word": word }, "changes": [], "conflicts": [],
            }));
        }
        let Some(near) = fix.strip_prefix("use:") else {
            return Ok(Value::Null);
        };
        Ok(json!({
            "title": "fix.replace",
            "titleParams": { "word": near },
            "changes": [{
                "path": path,
                "kind": "edit",
                "edits": [{ "start": place.start, "end": place.end, "old": word, "text": near }],
            }],
            "conflicts": [],
        }))
    }
}

impl Plugin for SpellingPlugin {
    fn call_extension(
        &self,
        cx: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        match method {
            "check" => Self::check(
                cx.host(),
                Path::new(args["path"].as_str().unwrap_or_default()),
            ),
            "quickFixes" | "quickFix" => Self::fix(cx.host(), &args),
            _ => Err(Error::new("plugin.extension.unsupported")
                .with("implementation", implementation)
                .with("method", method)),
        }
    }

    fn event(&self, cx: &Cx, topic: &str, _event: Value) {
        if topic == SETTINGS_CHANGED
            && let Err(error) = cx.host().check_files()
        {
            eprintln!("spelling: open files are not checked again: {error}");
        }
    }
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
