//! What stands at an offset of a file: a name or a value, and its path from the root.

use std::collections::HashMap;

use devforge_json_schema::{Span, Step};

use crate::parse::{Document, Entry, Key, Kind, Table, Value};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum What {
    /// A name in the object at the path.
    Name {
        /// In a table's header, and whether that is one of an array of tables.
        header: Option<bool>,
        /// Whether something follows the name already: `.`, `=` or the end of a header.
        followed: bool,
    },
    /// The value at the path.
    Value,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub what: What,
    pub path: Vec<Step>,
    /// The name or value there now; empty where nothing is typed yet.
    pub span: Span,
}

fn holds(span: Span, offset: usize) -> bool {
    span.start <= offset && offset <= span.end
}

/// The paths of the tables, in their order: each knows which of its arrays' items it is in.
fn paths(document: &Document) -> Vec<Vec<Step>> {
    let mut counts: HashMap<Vec<&str>, usize> = HashMap::new();
    let path = |table: &Table, counts: &HashMap<Vec<&str>, usize>| {
        let mut steps = Vec::new();
        let mut names = Vec::new();
        for key in &table.keys {
            names.push(key.name.as_str());
            steps.push(Step::Key(key.name.clone()));
            if let Some(count) = counts.get(&names) {
                steps.push(Step::Item(count - 1));
            }
        }
        steps
    };
    let mut paths = Vec::new();
    for table in &document.tables {
        if table.array {
            let names = table.keys.iter().map(|key| key.name.as_str()).collect();
            *counts.entry(names).or_default() += 1;
        }
        paths.push(path(table, &counts));
    }
    paths
}

/// The place at `offset`; nothing in a comment and between values.
pub fn at(document: &Document, offset: usize) -> Option<Place> {
    let inside = |span: &Span| span.start < offset && offset <= span.end;
    if document.comments.iter().any(inside) {
        return None;
    }
    let started = |table: &Table| table.header.start < offset;
    let Some(index) = document.tables.iter().rposition(started) else {
        return entries(&document.entries, Vec::new(), offset);
    };
    let table = &document.tables[index];
    if offset > table.header.end {
        return entries(&table.entries, paths(document).swap_remove(index), offset);
    }
    let open = table.header.start + if table.array { 2 } else { 1 };
    if offset < open {
        return None;
    }
    let mut place = name(&table.keys, Vec::new(), offset, Some(table.array));
    if let What::Name { followed, .. } = &mut place.what {
        *followed = true;
    }
    Some(place)
}

/// The place in `entries` of the table at `path`.
fn entries(entries: &[Entry], path: Vec<Step>, offset: usize) -> Option<Place> {
    let Some(entry) = entries.iter().find(|entry| holds(entry.span, offset)) else {
        return Some(Place {
            what: What::Name {
                header: None,
                followed: false,
            },
            path,
            span: Span::new(offset, offset),
        });
    };
    match entry.equals {
        Some(equals) if offset > equals => {
            let mut path = path;
            path.extend(entry.keys.iter().map(|key| Step::Key(key.name.clone())));
            value(&entry.value, path, offset)
        }
        equals => {
            let mut place = name(&entry.keys, path, offset, None);
            if let What::Name { followed, .. } = &mut place.what {
                *followed |= equals.is_some();
            }
            Some(place)
        }
    }
}

fn name(keys: &[Key], mut path: Vec<Step>, offset: usize, header: Option<bool>) -> Place {
    let at = keys.iter().position(|key| offset <= key.span.end);
    let before = at.unwrap_or(keys.len());
    path.extend(keys[..before].iter().map(|key| Step::Key(key.name.clone())));
    let here = at
        .map(|at| keys[at].span)
        .filter(|span| span.start <= offset);
    Place {
        what: What::Name {
            header,
            followed: at.is_some_and(|at| at + 1 < keys.len()),
        },
        path,
        span: here.unwrap_or(Span::new(offset, offset)),
    }
}

fn value(value: &Value, mut path: Vec<Step>, offset: usize) -> Option<Place> {
    let inside = value.span.start < offset && offset < value.span.end;
    match &value.kind {
        Kind::Array(items) if inside => {
            let found = items.iter().position(|item| holds(item.span, offset));
            // Between two items: the one that would stand there.
            let next = || items.iter().filter(|item| item.span.end < offset).count();
            path.push(Step::Item(found.unwrap_or_else(next)));
            match found {
                Some(found) => self::value(&items[found], path, offset),
                None => Some(Place {
                    what: What::Value,
                    path,
                    span: Span::new(offset, offset),
                }),
            }
        }
        Kind::Table(inner) if inside => entries(inner, path, offset),
        _ => Some(Place {
            what: What::Value,
            path,
            span: if holds(value.span, offset) {
                value.span
            } else {
                Span::new(offset, offset)
            },
        }),
    }
}

#[cfg(test)]
#[path = "place_test.rs"]
mod tests;
