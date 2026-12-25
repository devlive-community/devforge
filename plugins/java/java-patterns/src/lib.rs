//! Finds Java code by its structure and replaces it (see
//! [`pattern`]), and finds code that is in the project more than once (see [`duplicates`]).

pub mod duplicates;
pub mod files;
pub mod pattern;
pub mod tree;

use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use devforge_syntax::SyntaxNode;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::files::Texts;
use crate::pattern::{Pattern, Template};
use crate::tree::Span;

/// The most places a search tells.
const MOST_PLACES: usize = 2000;
/// The most groups of duplicates told.
const MOST_GROUPS: usize = 300;
/// The longest line shown.
const LONGEST: usize = 200;

#[derive(Debug, Deserialize)]
struct SearchArgs {
    pattern: String,
    /// What the places become, when they are to be replaced.
    template: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ReplaceArgs {
    pattern: String,
    template: String,
    /// The places to replace, as the search told them.
    places: Vec<Chosen>,
}

#[derive(Debug, Deserialize)]
struct Chosen {
    path: PathBuf,
    start: usize,
    end: usize,
}

#[derive(Debug, Deserialize)]
struct DuplicatesArgs {
    least: usize,
    #[serde(default)]
    alike: bool,
}

fn parse<T: serde::de::DeserializeOwned>(args: Value) -> Result<T> {
    serde_json::from_value(args)
        .map_err(|error| Error::new("plugin.params.invalid").with("reason", error.to_string()))
}

/// Answers `method` of the window for the project folder `project`.
pub fn answer(project: &Path, texts: &dyn Texts, method: &str, params: Value) -> Result<Value> {
    match method {
        "search" => {
            let args: SearchArgs = parse(params)?;
            search(project, texts, &args.pattern, args.template.as_deref())
        }
        "replace" => replace(project, texts, parse(params)?),
        // The text of a place, to compare it.
        "code" => {
            let Chosen { path, start, end } = parse(params)?;
            let text = Some(&path)
                .filter(|path| path.starts_with(project))
                .and_then(|path| files::text(texts, path))
                .filter(|text| text.get(start..end).is_some())
                .ok_or_else(|| Error::new("patterns.changed"))?;
            Ok(json!({ "code": outdented(&text, Span { start, end }) }))
        }
        "duplicates" => duplicated(project, texts, &parse(params)?),
        _ => Err(Error::new("plugin.ui-request.unsupported").with("method", method)),
    }
}

/// Where `span` is, as the page opens it, with its first line.
fn place(text: &str, span: Span) -> Value {
    let line_start = text[..span.start].rfind('\n').map_or(0, |p| p + 1);
    let line_end = text[span.start..]
        .find('\n')
        .map_or(text.len(), |p| span.start + p);
    let from = text[line_start..span.start].encode_utf16().count();
    let length = text[span.start..span.end.min(line_end)]
        .encode_utf16()
        .count();
    // On one line, so that a member shows more than its first annotation.
    let words: Vec<&str> = text[line_start..span.end.max(line_end)]
        .split_whitespace()
        .take(LONGEST)
        .collect();
    let shown: String = words.join(" ").chars().take(LONGEST).collect();
    json!({
        "at": {
            "line": text[..span.start].matches('\n').count(),
            "from": from,
            "to": from + length,
        },
        "lines": text[span.start..span.end].matches('\n').count() + 1,
        "text": shown,
        "start": span.start,
        "end": span.end,
    })
}

fn errors(text: &str) -> usize {
    devforge_java_parser::parse(text).errors.len()
}

fn search(
    project: &Path,
    texts: &dyn Texts,
    pattern: &str,
    template: Option<&str>,
) -> Result<Value> {
    let pattern = Pattern::parse(pattern)?;
    let template = template
        .map(|template| Template::parse(template, &pattern))
        .transpose()?;
    let mut count = 0;
    let read = files::read(project, texts, &|text: &str, root: &SyntaxNode| {
        let found = pattern.find(root);
        let places: Vec<Value> = found
            .iter()
            .map(|found| {
                let mut place = place(text, found.span);
                if let Some(template) = &template {
                    place["after"] = json!(template.fill(text, found));
                }
                place
            })
            .collect();
        (!places.is_empty()).then_some(places)
    });
    let mut limited = false;
    let mut answer = Vec::new();
    for (path, mut places) in read.found {
        let left = MOST_PLACES - count;
        if places.len() > left {
            limited = true;
            places.truncate(left);
        }
        if places.is_empty() {
            break;
        }
        count += places.len();
        answer.push(json!({
            "path": path, "relative": files::relative(project, &path), "places": places,
        }));
    }
    Ok(
        json!({ "files": answer, "count": count, "limited": limited || read.limited, "read": read.files }),
    )
}

fn replace(project: &Path, texts: &dyn Texts, args: ReplaceArgs) -> Result<Value> {
    let pattern = Pattern::parse(&args.pattern)?;
    let template = Template::parse(&args.template, &pattern)?;
    let mut changes = Vec::new();
    let (mut done, mut left) = (0, 0);
    let mut paths: Vec<&PathBuf> = args.places.iter().map(|chosen| &chosen.path).collect();
    paths.sort_unstable();
    paths.dedup();
    for path in paths {
        let wanted = || args.places.iter().filter(|chosen| &chosen.path == path);
        let text = path
            .starts_with(project)
            .then(|| files::text(texts, path))
            .flatten();
        let Some(text) = text else {
            left += wanted().count();
            continue;
        };
        let parsed = devforge_java_parser::parse(&text);
        let found = pattern.find(&parsed.syntax());
        let mut edits = Vec::new();
        for chosen in wanted() {
            // It may have been changed since it was searched.
            let place = found
                .iter()
                .find(|f| f.span.start == chosen.start && f.span.end == chosen.end);
            let Some(place) = place else {
                left += 1;
                continue;
            };
            let filled = template.fill(&text, place);
            let Span { start, end } = place.span;
            // What is no right Java after it stays as it is.
            let after = format!("{}{filled}{}", &text[..start], &text[end..]);
            if errors(&after) > parsed.errors.len() {
                left += 1;
                continue;
            }
            edits.push(
                json!({ "start": start, "end": end, "old": &text[start..end], "text": filled }),
            );
        }
        if !edits.is_empty() {
            done += edits.len();
            changes.push(json!({ "path": path, "kind": "edit", "edits": edits }));
        }
    }
    Ok(json!({
        "changeSet": { "title": "patterns.replace.title", "titleParams": { "count": done }, "changes": changes },
        "done": done,
        "left": left,
    }))
}

fn duplicated(project: &Path, texts: &dyn Texts, args: &DuplicatesArgs) -> Result<Value> {
    let read = files::read(project, texts, &|_: &str, root: &SyntaxNode| {
        Some(duplicates::read(root, args.alike))
    });
    let (paths, lists): (Vec<PathBuf>, Vec<duplicates::Lists>) = read.found.into_iter().unzip();
    let mut groups = duplicates::find(&lists, args.least.max(10));
    let count = groups.len();
    groups.truncate(MOST_GROUPS);
    let mut held: std::collections::HashMap<usize, Option<String>> =
        std::collections::HashMap::new();
    let mut answer = Vec::new();
    for group in &groups {
        let mut places = Vec::new();
        for found in &group.places {
            let path = &paths[found.file];
            let text = held
                .entry(found.file)
                .or_insert_with(|| files::text(texts, path));
            // Changed while it was read.
            let Some(text) = text
                .as_ref()
                .filter(|text| text.get(found.span.start..found.span.end).is_some())
            else {
                continue;
            };
            let mut place = place(text, found.span);
            place["path"] = json!(path);
            place["relative"] = json!(files::relative(project, path));
            places.push(place);
        }
        if places.len() > 1 {
            answer.push(json!({ "size": group.size, "places": places }));
        }
    }
    Ok(json!({ "groups": answer, "count": count, "limited": read.limited, "read": read.files }))
}

/// The code at `span` without the indent of its first line.
fn outdented(text: &str, span: Span) -> String {
    let line = text[..span.start].rfind('\n').map_or(0, |p| p + 1);
    let indent = &text[line..span.start];
    let code = &text[span.start..span.end];
    if indent.is_empty() || !indent.trim().is_empty() {
        return code.to_string();
    }
    code.replace(&format!("\n{indent}"), "\n")
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
