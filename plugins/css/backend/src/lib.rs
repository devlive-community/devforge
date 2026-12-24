//! The CSS plugin's code: `completion` and `hover` in style sheets, and in the `<style>`
//! elements of pages and Vue components.

pub mod place;
pub mod words;

use std::ops::Range;
use std::path::PathBuf;

use devforge_base::{Error, Result};
use devforge_process_sdk::{Cx, Plugin};
use serde_json::{Value, json};

use crate::place::{At, Place};
use crate::words::{COLORS, EVERYWHERE, WORDS, Word};

/// The CSS plugin as the IDE runs it.
#[derive(Debug, Default)]
pub struct CssPlugin;

#[derive(Debug, serde::Deserialize)]
struct Args {
    #[serde(default)]
    path: PathBuf,
    text: String,
    #[serde(default)]
    offset: usize,
}

impl Plugin for CssPlugin {
    fn call_extension(
        &self,
        _host: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        if implementation == "css" {
            answer(method, args)
        } else {
            Err(Error::new("plugin.extension.unsupported").with("implementation", implementation))
        }
    }
}

/// Answers `method` of the language service.
pub fn answer(method: &str, args: Value) -> Result<Value> {
    let Args { path, text, offset } = serde_json::from_value(args)
        .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))?;
    let extension = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let found = place::sheet(&extension, &text, offset).and_then(|(sheet, slashes)| {
        let at = place::at(&text[sheet.clone()], offset - sheet.start, slashes)?;
        Some((sheet, at))
    });
    match method {
        "completion" => {
            let items = found.map_or_else(Vec::new, |(sheet, at)| {
                complete(&text[sheet.clone()], &at, sheet.start, extension == "less")
            });
            Ok(json!({ "items": items }))
        }
        "hover" => Ok(found
            .and_then(|(sheet, at)| {
                let word = &text[sheet.clone()][at.word.clone()];
                let known = lookup(&at, word)?;
                let span = moved(&at.word, sheet.start);
                Some(json!({ "markdown": describe(known), "start": span.start, "end": span.end }))
            })
            .unwrap_or(Value::Null)),
        _ => Err(Error::new("plugin.extension.unsupported").with("method", method)),
    }
}

fn moved(span: &Range<usize>, by: usize) -> Range<usize> {
    span.start + by..span.end + by
}

fn property(name: &str) -> Option<&'static Word> {
    let name = name.to_lowercase();
    WORDS.properties.iter().find(|word| word.name == name)
}

/// What is known of `word` at a place.
fn lookup(at: &At, word: &str) -> Option<&'static Word> {
    let word = word.to_lowercase();
    let among = |words: &'static [Word]| words.iter().find(|known| known.name == word);
    if word.starts_with('@') {
        return among(&WORDS.rules);
    }
    match &at.place {
        Place::Value(name) => property(name).and_then(|known| among(&known.values)),
        Place::Property if !word.starts_with(':') => among(&WORDS.properties),
        _ => among(&WORDS.pseudos),
    }
    .or_else(|| {
        let pseudo = |known: &&Word| known.name.trim_end_matches("()") == word;
        word.starts_with(':')
            .then(|| WORDS.pseudos.iter().find(pseudo))
            .flatten()
    })
}

fn describe(word: &Word) -> String {
    let form = if word.syntax.is_empty() {
        word.name.clone()
    } else {
        format!("{}: {}", word.name, word.syntax)
    };
    let mut parts = vec![format!("```css\n{form}\n```")];
    if !word.about.is_empty() {
        parts.push(word.about.clone());
    }
    if !word.more.is_empty() {
        parts.push(format!("[MDN]({})", word.more));
    }
    parts.join("\n\n")
}

/// What may be written at a place of `sheet`, which starts at `base` of its file.
fn complete(sheet: &str, at: &At, base: usize, less: bool) -> Vec<Value> {
    let span = moved(&at.word, base);
    let word = &sheet[at.word.clone()];
    let item = |label: &str, kind: &str, insert: &str, sort: u8| {
        json!({
            "label": label, "kind": kind, "insert": insert, "sort": format!("{sort}{label}"),
            "start": span.start, "end": span.end,
        })
    };
    let known = |known: &Word, kind: &str, insert: &str| {
        let sort = if known.common { 1 } else { 2 };
        let mut item = item(&known.name, kind, insert, if known.old { 3 } else { sort });
        item["deprecated"] = json!(known.old);
        if !known.about.is_empty() {
            item["documentation"] = json!(known.about);
        }
        item
    };
    let variables = || {
        place::variables(sheet, less)
            .into_iter()
            // The one being written is no choice.
            .filter(|name| *name != word)
    };
    if word.starts_with('$') || less && word.starts_with('@') && at.place != Place::Selector {
        return variables()
            .filter(|name| !name.starts_with("--"))
            .map(|name| item(name, "variable", name, 0))
            .collect();
    }
    if word.starts_with('@') {
        let rules = WORDS.rules.iter();
        return rules
            .map(|rule| known(rule, "keyword", &format!("{} ", rule.name)))
            .collect();
    }
    let pseudos = || {
        let all = WORDS.pseudos.iter();
        all.filter(|pseudo| {
            pseudo
                .name
                .starts_with(word.split(char::is_alphanumeric).next().unwrap_or_default())
        })
        .map(|pseudo| known(pseudo, "keyword", pseudo.name.trim_end_matches("()")))
        .collect::<Vec<_>>()
    };
    match &at.place {
        Place::Property => {
            if word.starts_with(':') {
                return pseudos();
            }
            let colon = sheet[at.word.end..]
                .trim_start_matches(' ')
                .starts_with(':');
            WORDS
                .properties
                .iter()
                .map(|property| {
                    let insert = if colon {
                        property.name.clone()
                    } else {
                        format!("{}: ", property.name)
                    };
                    known(property, "property", &insert)
                })
                .chain(
                    variables()
                        .filter(|name| name.starts_with("--"))
                        .map(|name| item(name, "variable", name, 4)),
                )
                .collect()
        }
        Place::Value(name) => {
            let property = property(name);
            // `a:hover` of a nested rule reads like a value until its block opens.
            if property.is_none() && word.starts_with(':') {
                return pseudos();
            }
            let mut items: Vec<Value> = property
                .into_iter()
                .flat_map(|property| &property.values)
                .map(|value| known(value, "value", &value.name))
                .collect();
            // After `display:` without a space the colon counts as part of the word.
            let colors = property.is_none_or(|property| property.color);
            let own = |name: &str| items.iter().any(|item| item["label"] == name);
            let mut more: Vec<Value> = variables()
                .map(|name| {
                    let insert =
                        if name.starts_with("--") && !sheet[..at.word.start].ends_with("var(") {
                            format!("var({name})")
                        } else {
                            name.to_string()
                        };
                    item(name, "variable", &insert, 1)
                })
                .collect();
            if colors {
                more.extend(
                    COLORS
                        .split(' ')
                        .filter(|c| !own(c))
                        .map(|c| item(c, "value", c, 3)),
                );
            }
            more.extend(
                EVERYWHERE
                    .iter()
                    .filter(|v| !own(v))
                    .map(|v| item(v, "value", v, 4)),
            );
            items.extend(more);
            if word.starts_with(':') {
                for item in &mut items {
                    item["start"] = json!(span.start + 1);
                }
            }
            items
        }
        Place::Selector if word.starts_with(':') => pseudos(),
        Place::Selector | Place::Rule => Vec::new(),
    }
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
