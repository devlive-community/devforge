//! The Markdown plugin's code. The file checker marks links that lead nowhere (see
//! [`places::broken`]); the language service completes links and, at Show Fixes, aligns a table
//! or writes the table of contents; the formatter does both for the whole document.

pub mod contents;
pub mod document;
pub mod places;
pub mod tables;

use std::ops::Range;
use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use devforge_process_sdk::{Cx, Host, Plugin, SETTINGS_CHANGED};
use serde_json::{Value, json};

/// The largest file checked, in bytes.
const LARGEST: usize = 2 * 1024 * 1024;
const CHECK_LINKS: &str = "markdown.checkLinks";

/// The Markdown plugin as the IDE runs it.
#[derive(Debug, Clone, Copy, Default)]
pub struct MarkdownPlugin;

#[derive(Debug, serde::Deserialize)]
struct Args {
    #[serde(default)]
    path: PathBuf,
    #[serde(default)]
    text: String,
    #[serde(default)]
    offset: usize,
    #[serde(default)]
    fix: Option<String>,
}

/// The findings of the document at `path`, by line and column from 1.
pub fn findings(path: &Path, text: &str) -> Vec<Value> {
    let (mut line, mut seen) = (1, 0);
    places::broken(path, text)
        .into_iter()
        .map(|broken| {
            let Range { start, end } = broken.span;
            line += text[seen..start].matches('\n').count();
            seen = start;
            let begin = text[..start].rfind('\n').map_or(0, |n| n + 1);
            json!({
                "line": line,
                "column": text[begin..start].chars().count() + 1,
                "length": text[start..end].chars().count(),
                "severity": "warning",
                "key": broken.key,
                "params": { broken.name: broken.about },
            })
        })
        .collect()
}

/// `text` with its tables aligned and its table of contents brought up to date.
pub fn format(text: &str) -> String {
    let mut out = text.to_string();
    for (span, aligned) in tables::tables(text).into_iter().rev() {
        out.replace_range(span, &aligned);
    }
    if let Some(place) = contents::place(&out) {
        let table = contents::table(&out, &place);
        out.replace_range(place, &table);
    }
    out
}

/// What can be done at `offset`: which fix, where, and what comes there.
pub fn fixes(text: &str, offset: usize) -> Vec<(&'static str, Range<usize>, String)> {
    let mut found = Vec::new();
    let at = |span: &Range<usize>| (span.start..=span.end).contains(&offset);
    if let Some((span, aligned)) = tables::tables(text).into_iter().find(|(span, _)| at(span))
        && text[span.clone()] != aligned
    {
        found.push(("fix.table", span, aligned));
    }
    if let Some(place) = contents::place(text) {
        let table = contents::table(text, &place);
        if at(&place) && text[place.clone()] != table {
            found.push(("fix.tocUpdate", place, table));
        }
        return found;
    }
    // Before a heading, or on an empty line outside of code.
    let heading = document::headings(text).into_iter().find(|h| at(&h.span));
    let here = match heading {
        // After the title of the document, before any other.
        Some(heading) if heading.level == 1 => Some((heading.span.end, "\n\n", "")),
        Some(heading) => Some((heading.span.start, "", "\n\n")),
        None => document::lines(text)
            .into_iter()
            .find(|line| line.text.trim().is_empty() && (line.start..=line.end()).contains(&offset))
            .map(|line| (line.start, "", "")),
    };
    if let Some((start, before, after)) = here {
        let place = start..start;
        if document::headings(text)
            .iter()
            .any(|h| h.level > 1 && h.span.start >= start)
        {
            let table = contents::table(text, &place);
            found.push(("fix.tocInsert", place, format!("{before}{table}{after}")));
        }
    }
    found
}

fn fix(args: &Args) -> Value {
    let found = fixes(&args.text, args.offset);
    let Some(wanted) = &args.fix else {
        let listed: Vec<Value> = found
            .iter()
            .map(|(key, ..)| json!({ "id": key, "title": key }))
            .collect();
        return if listed.is_empty() {
            Value::Null
        } else {
            json!({ "fixes": listed })
        };
    };
    let Some((key, span, text)) = found.into_iter().find(|(key, ..)| key == wanted) else {
        return Value::Null;
    };
    json!({
        "title": key,
        "changes": [{
            "path": args.path,
            "kind": "edit",
            "edits": [{ "start": span.start, "end": span.end, "old": args.text[span], "text": text }],
        }],
        "conflicts": [],
    })
}

fn check(host: &Host, path: &Path) -> Result<Value> {
    if host.settings(&[CHECK_LINKS])?.get(CHECK_LINKS) == Some(&Value::Bool(false)) {
        return Ok(Value::Null);
    }
    // A file that is gone or no text has no links.
    match std::fs::read_to_string(path) {
        Ok(text) if text.len() <= LARGEST => Ok(json!({ "findings": findings(path, &text) })),
        _ => Ok(Value::Null),
    }
}

impl Plugin for MarkdownPlugin {
    fn call_extension(
        &self,
        cx: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        let args: Args = serde_json::from_value(args)
            .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))?;
        match method {
            "check" => check(cx.host(), &args.path),
            "format" => Ok(json!({ "text": format(&args.text) })),
            "completion" => {
                Ok(json!({ "items": places::complete(&args.path, &args.text, args.offset) }))
            }
            "quickFixes" | "quickFix" => Ok(fix(&args)),
            _ => Err(Error::new("plugin.extension.unsupported")
                .with("implementation", implementation)
                .with("method", method)),
        }
    }

    fn event(&self, cx: &Cx, topic: &str, _event: Value) {
        if topic == SETTINGS_CHANGED
            && let Err(error) = cx.host().check_files()
        {
            eprintln!("markdown: open files are not checked again: {error}");
        }
    }
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
