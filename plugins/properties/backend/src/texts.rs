//! The texts of one file of translations by their keys, whichever [`Format`] it is in: what
//! there is, and the file's text with one more, less or renamed. In JSON and YAML the keys of
//! maps in each other are joined by dots, `order.paid`, as the code that uses them names them.

mod json;
mod yaml;

use std::ops::Range;
use std::path::Path;

use devforge_properties_ide::{Entry, entries, escape_key, escape_value};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Format {
    Properties,
    Json,
    Yaml,
}

impl Format {
    pub fn of(path: &Path) -> Option<Self> {
        match path.extension()?.to_str()? {
            "properties" => Some(Self::Properties),
            "json" => Some(Self::Json),
            "yml" | "yaml" => Some(Self::Yaml),
            _ => None,
        }
    }
}

/// Something with a key in JSON or YAML.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Item {
    /// The keys of the maps it is in, and its own.
    path: Vec<String>,
    key: Range<usize>,
    value: Range<usize>,
    /// None for what is no text: a map, a list, a number.
    text: Option<String>,
    map: bool,
}

impl Item {
    fn parent(&self) -> &[String] {
        &self.path[..self.path.len() - 1]
    }
}

/// Why a file cannot get a key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// The file cannot be read as its format.
    Broken,
    /// This key is there, and holds something else.
    Taken(String),
}

type Changed = Result<String, Refused>;

/// How the file of a language is read: some YAML files hold their texts under the language.
#[derive(Debug, Clone, Copy)]
pub struct File<'a> {
    pub format: Format,
    pub language: &'a str,
    pub text: &'a str,
}

fn same_language(a: &str, b: &str) -> bool {
    a.replace('-', "_")
        .eq_ignore_ascii_case(&b.replace('-', "_"))
}

impl File<'_> {
    fn items(&self) -> Result<Vec<Item>, Refused> {
        match self.format {
            Format::Json => json::items(self.text),
            _ => Ok(yaml::items(self.text)),
        }
    }

    /// The key all texts are under, when that is the file's language.
    fn root_of(&self, items: &[Item]) -> Vec<String> {
        let mut top = items.iter().filter(|item| item.path.len() == 1);
        match (top.next(), top.next()) {
            (Some(only), None)
                if self.format == Format::Yaml && same_language(&only.path[0], self.language) =>
            {
                only.path.clone()
            }
            _ => Vec::new(),
        }
    }

    /// Whether its texts are under its language, as Rails has them.
    pub fn rooted(&self) -> bool {
        self.format == Format::Yaml && !self.root_of(&yaml::items(self.text)).is_empty()
    }

    /// Whether keys with dots stand in it as they are, instead of as maps; none when it has
    /// neither.
    pub fn flat(&self) -> Option<bool> {
        let items = self.items().ok()?;
        let root = self.root_of(&items);
        let mut inner = items.iter().filter(|item| item.path.len() > root.len());
        if inner.clone().any(|item| item.map) {
            return Some(false);
        }
        inner
            .any(|item| item.path.last().is_some_and(|key| key.contains('.')))
            .then_some(true)
    }

    /// Its texts, in order.
    pub fn entries(&self) -> Vec<Entry> {
        if self.format == Format::Properties {
            return entries(self.text);
        }
        let items = self.items().unwrap_or_default();
        let root = self.root_of(&items).len();
        let texts = items.into_iter().filter(|item| item.path.len() > root);
        texts
            .filter_map(|item| {
                Some(Entry {
                    key: item.path[root..].join("."),
                    value: item.text?,
                    key_range: item.key,
                    value_range: item.value,
                    separated: true,
                })
            })
            .collect()
    }

    /// Its text with `key` as `value`. A key not there yet goes beside the one next to it in
    /// `order`; `flat` is how it is written where the file does not tell.
    pub fn set(&self, key: &str, value: &str, order: &[String], flat: bool) -> Changed {
        if self.format == Format::Properties {
            return Ok(set_property(self.text, key, value, order));
        }
        let items = self.items()?;
        let root = self.root_of(&items);
        let name = |item: &Item| {
            let own = item.path.get(root.len()..).unwrap_or_default();
            own.join(".")
        };
        // Given twice, the later one counts.
        let own = items
            .iter()
            .rev()
            .filter(|item| item.path.len() > root.len());
        if let Some(there) = own.clone().find(|item| name(item) == key) {
            if there.text.is_none() {
                return Err(Refused::Taken(key.to_string()));
            }
            let mut text = self.text.to_string();
            let written = match self.format {
                Format::Json => json::quoted(value),
                _ => yaml::scalar(
                    value,
                    &self.text[there.value.clone()],
                    there.value.is_empty(),
                ),
            };
            text.replace_range(there.value.clone(), &written);
            return Ok(text);
        }
        let flat = self.flat().unwrap_or(flat);
        let inside = |item: &&Item| key.starts_with(&format!("{}.", name(item)));
        let mut parent: Vec<String> = root.clone();
        let mut rest = key;
        if !flat && let Some(near) = own.filter(inside).max_by_key(|item| item.path.len()) {
            // An empty map of YAML looks like an empty text.
            if !near.map && !(self.format == Format::Yaml && near.value.is_empty()) {
                return Err(Refused::Taken(name(near)));
            }
            parent.clone_from(&near.path);
            rest = &key[name(near).len() + 1..];
        }
        let whole = flat || rest.split('.').any(str::is_empty);
        let steps: Vec<&str> = if whole {
            vec![rest]
        } else {
            rest.split('.').collect()
        };
        let siblings: Vec<&Item> = items
            .iter()
            .filter(|item| item.path.len() == parent.len() + 1 && item.parent() == parent)
            .collect();
        let there = |other: &String| {
            let beside = |item: &&&Item| {
                let name = name(item);
                *other == name || other.starts_with(&format!("{name}."))
            };
            siblings.iter().rev().find(beside).copied()
        };
        let at = order.iter().position(|other| other == key);
        let before = at.and_then(|at| order[..at].iter().rev().find_map(there));
        let after = at.and_then(|at| order[at + 1..].iter().find_map(there));
        let place = match (before, after, siblings.last()) {
            (Some(item), _, _) => Place::After(item),
            (None, Some(item), _) => Place::Before(item),
            (None, None, Some(item)) => Place::After(item),
            (None, None, None) => Place::Alone(items.iter().find(|item| item.path == parent)),
        };
        Ok(match self.format {
            Format::Json => json::insert(self.text, &items, &place, &steps, value),
            _ => yaml::insert(self.text, &items, &place, &steps, value),
        })
    }

    /// Its text without `key`; none when it does not have it.
    pub fn remove(&self, key: &str) -> Option<String> {
        if self.format == Format::Properties {
            return remove_property(self.text, key);
        }
        let items = self.items().ok()?;
        let root = self.root_of(&items);
        let mut path = items
            .iter()
            .find(|item| {
                item.text.is_some()
                    && item
                        .path
                        .get(root.len()..)
                        .is_some_and(|own| !own.is_empty() && own.join(".") == key)
            })?
            .path
            .clone();
        // A map that would be empty goes with it.
        while path.len() > root.len() + 1 {
            let parent = &path[..path.len() - 1];
            let children = |item: &&Item| item.parent() == parent;
            if items.iter().filter(children).count() > 1 {
                break;
            }
            path.pop();
        }
        let text = match self.format {
            Format::Json => json::remove(self.text, &items, &path),
            _ => yaml::remove(self.text, &items, &path),
        };
        // It may be given twice.
        let again = File {
            text: &text,
            ..*self
        };
        Some(again.remove(key).unwrap_or(text))
    }

    /// Its text with `key` called `to`; none when it does not have it.
    pub fn rename(&self, key: &str, to: &str) -> Option<Changed> {
        let there: Vec<Entry> = self.entries();
        let there: Vec<&Entry> = there.iter().filter(|entry| entry.key == key).collect();
        let last = there.last()?;
        let in_place = if self.format == Format::Properties {
            Some(escape_key(to, escapes(self.text)))
        } else {
            let items = self.items().ok()?;
            let item = items.iter().find(|item| item.key == last.key_range)?;
            // The keys of the maps around it stay, when the new name starts with them.
            let own = item.path.last()?;
            let around = &key[..key.len() - own.len()];
            // Elsewhere, it is taken out and put there.
            let new = to.strip_prefix(around).unwrap_or_default();
            let simple = own.contains('.') || !new.contains('.');
            (simple && !new.is_empty()).then(|| match self.format {
                Format::Json => json::quoted(new),
                _ => yaml::key(new),
            })
        };
        if let Some(written) = in_place {
            let mut text = self.text.to_string();
            for entry in there.iter().rev() {
                text.replace_range(entry.key_range.clone(), &written);
            }
            return Some(Ok(text));
        }
        let without = self.remove(key)?;
        let rest = File {
            text: &without,
            ..*self
        };
        Some(rest.set(to, &last.value, &[], false))
    }
}

/// Where something new goes.
#[derive(Debug)]
enum Place<'a> {
    After(&'a Item),
    Before(&'a Item),
    /// The first in this map, or in the file.
    Alone(Option<&'a Item>),
}

fn line_start(text: &str, at: usize) -> usize {
    text[..at].rfind('\n').map_or(0, |p| p + 1)
}

/// The white space the line of `at` starts with.
fn indent(text: &str, at: usize) -> &str {
    let line = &text[line_start(text, at)..];
    &line[..line.len() - line.trim_start_matches([' ', '\t']).len()]
}

fn newline(text: &str) -> &'static str {
    if text.contains("\r\n") { "\r\n" } else { "\n" }
}

/// What one level more is indented by.
fn unit(text: &str, items: &[Item]) -> String {
    let step = items.iter().find_map(|item| {
        let own = indent(text, item.key.start);
        let around = items.iter().find(|other| other.path == item.parent());
        let outer = around.map_or("", |around| indent(text, around.key.start));
        own.strip_prefix(outer).filter(|step| !step.is_empty())
    });
    step.unwrap_or("  ").to_string()
}

/// Whether what is not ASCII is written as `\uXXXX` in `text`.
fn escapes(text: &str) -> bool {
    text.is_ascii() && text.contains("\\u")
}

fn set_property(text: &str, key: &str, value: &str, order: &[String]) -> String {
    let all = entries(text);
    let written = escape_value(value, escapes(text));
    let mut out = text.to_string();
    // Given twice, the later one counts.
    if let Some(entry) = all.iter().rev().find(|entry| entry.key == key) {
        // A key alone on its line has no separator yet.
        let lead = if entry.separated { "" } else { "=" };
        out.replace_range(entry.value_range.clone(), &format!("{lead}{written}"));
        return out;
    }
    let line = newline(text);
    let spaced = all
        .first()
        .is_some_and(|entry| text[entry.key_range.end..].starts_with(" = "));
    let property = format!(
        "{}{}{written}",
        escape_key(key, escapes(text)),
        if spaced { " = " } else { "=" }
    );
    let there = |other: &String| all.iter().rev().find(|entry| entry.key == *other);
    let at = order.iter().position(|other| other == key);
    let before = at.and_then(|at| order[..at].iter().rev().find_map(there));
    let after = at.and_then(|at| order[at + 1..].iter().find_map(there));
    let (at, new) = match (before, after) {
        (Some(entry), _) => (entry.value_range.end, format!("{line}{property}")),
        (None, Some(entry)) => (
            line_start(text, entry.key_range.start),
            format!("{property}{line}"),
        ),
        (None, None) if text.is_empty() || text.ends_with('\n') => {
            (text.len(), format!("{property}{line}"))
        }
        (None, None) => (text.len(), format!("{line}{property}{line}")),
    };
    out.insert_str(at, &new);
    out
}

/// `text` without the lines of `key`.
fn remove_property(text: &str, key: &str) -> Option<String> {
    let mut out = text.to_string();
    let all = entries(text);
    let gone: Vec<&Entry> = all.iter().filter(|entry| entry.key == key).collect();
    for entry in gone.iter().rev() {
        let end = text[entry.value_range.end..]
            .find('\n')
            .map_or(text.len(), |p| entry.value_range.end + p + 1);
        out.replace_range(line_start(text, entry.key_range.start)..end, "");
    }
    (!gone.is_empty()).then_some(out)
}

#[cfg(test)]
#[path = "texts_test.rs"]
mod tests;
