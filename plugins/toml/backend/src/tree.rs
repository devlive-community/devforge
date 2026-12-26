//! The one value a file's tables and dotted keys make together, and what is given twice.

use std::collections::HashMap;

use devforge_json_schema::{Instance, Kind as Given, Property, Span, Step};

use crate::parse::{Document, Entry, Key, Kind, Problem, Value};

/// How a table came to be, which says what may still be added to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum How {
    /// By a header of its own.
    Header,
    /// By the header of a table in it.
    Implied,
    /// By a dotted key.
    Dotted,
    /// Between braces: it is whole.
    Inline,
}

#[derive(Debug)]
enum Node {
    Leaf(Instance),
    Table { how: How, mark: Span, map: Map },
    Tables { mark: Span, maps: Vec<(Span, Map)> },
}

#[derive(Debug, Default)]
struct Map {
    span: Span,
    properties: Vec<(Key, Node)>,
    index: HashMap<String, usize>,
}

impl Map {
    fn get(&mut self, name: &str) -> Option<&mut Node> {
        let at = *self.index.get(name)?;
        Some(&mut self.properties[at].1)
    }

    fn put(&mut self, key: &Key, node: Node) -> &mut Node {
        self.index.insert(key.name.clone(), self.properties.len());
        self.properties.push((key.clone(), node));
        let last = self.properties.len() - 1;
        &mut self.properties[last].1
    }

    /// The table `key` names in this one, made `how` when there is none; nothing when it is no
    /// table that `how` may add to.
    fn table(&mut self, key: &Key, how: How) -> Option<&mut Self> {
        if !self.index.contains_key(&key.name) {
            let map = Self {
                span: key.span,
                ..Self::default()
            };
            let mark = key.span;
            self.put(key, Node::Table { how, mark, map });
        }
        match self.get(&key.name)? {
            Node::Leaf(_) => None,
            Node::Table { how: was, map, .. } => {
                let open = match how {
                    How::Dotted => matches!(was, How::Dotted | How::Implied),
                    _ => *was != How::Inline,
                };
                open.then_some(map)
            }
            Node::Tables { maps, .. } => {
                let last = maps.last_mut().filter(|_| how != How::Dotted);
                last.map(|(_, map)| map)
            }
        }
    }
}

struct Builder<'a> {
    problems: &'a mut Vec<Problem>,
}

impl Builder<'_> {
    fn twice(&mut self, key: &'static str, keys: &[Key]) {
        let (Some(first), Some(last)) = (keys.first(), keys.last()) else {
            return;
        };
        let names: Vec<&str> = keys.iter().map(|key| key.name.as_str()).collect();
        self.problems.push(Problem {
            span: Span::new(first.span.start, last.span.end),
            key,
            name: Some(names.join(".")),
            warning: false,
        });
    }

    fn entries(&mut self, map: &mut Map, entries: &[Entry]) {
        'entries: for entry in entries {
            map.span.end = map.span.end.max(entry.span.end);
            let Some((last, before)) = entry.keys.split_last() else {
                continue;
            };
            let mut at = &mut *map;
            for key in before {
                match at.table(key, How::Dotted) {
                    Some(next) => at = next,
                    None => {
                        self.twice("toml.duplicate-key", &entry.keys);
                        continue 'entries;
                    }
                }
            }
            if at.index.contains_key(&last.name) {
                self.twice("toml.duplicate-key", &entry.keys);
                continue;
            }
            let node = self.node(&entry.value, Some(last.span));
            at.put(last, node);
        }
    }

    fn node(&mut self, value: &Value, key: Option<Span>) -> Node {
        let mark = key.unwrap_or(Span::new(value.span.start, value.span.start + 1));
        let leaf = |kind, mark| {
            Node::Leaf(Instance {
                span: value.span,
                mark,
                kind,
            })
        };
        match &value.kind {
            Kind::String(text) => leaf(Given::String(text.clone()), value.span),
            Kind::Number(n) => leaf(Given::Number(*n), value.span),
            Kind::Bool(b) => leaf(Given::Bool(*b), value.span),
            // Schemas have no word for dates.
            Kind::Date | Kind::Invalid => leaf(Given::Invalid, value.span),
            Kind::Array(items) => {
                let items = items.iter().map(|item| self.node(item, None));
                leaf(Given::Array(items.map(instance).collect()), mark)
            }
            Kind::Table(entries) => {
                let mut map = Map {
                    span: value.span,
                    ..Map::default()
                };
                self.entries(&mut map, entries);
                Node::Table {
                    how: How::Inline,
                    mark,
                    map,
                }
            }
        }
    }
}

fn object(map: Map, mark: Span) -> Instance {
    let property = |(key, node): (Key, Node)| Property {
        key: key.name,
        key_span: key.span,
        value: instance(node),
    };
    Instance {
        span: map.span,
        mark,
        kind: Given::Object(map.properties.into_iter().map(property).collect()),
    }
}

fn instance(node: Node) -> Instance {
    match node {
        Node::Leaf(instance) => instance,
        Node::Table { mark, map, .. } => object(map, mark),
        Node::Tables { mark, maps } => {
            let items: Vec<Instance> = maps
                .into_iter()
                .map(|(mark, map)| object(map, mark))
                .collect();
            Instance {
                span: mark,
                mark,
                kind: Given::Array(items),
            }
        }
    }
}

/// The value `document` says, with what is wrong in it as a whole added to its problems.
pub fn build(document: &mut Document) -> Instance {
    let mut problems = std::mem::take(&mut document.problems);
    let mut builder = Builder {
        problems: &mut problems,
    };
    let mut root = Map::default();
    builder.entries(&mut root, &document.entries);
    for table in &document.tables {
        // What cannot be put in its place is still read for mistakes of its own.
        let mut aside = Map::default();
        let map = place(&mut root, table.array, &table.keys, table.header);
        if map.is_none() && !table.keys.is_empty() {
            builder.twice("toml.duplicate-table", &table.keys);
        }
        builder.entries(map.unwrap_or(&mut aside), &table.entries);
    }
    problems.sort_by_key(|p| (p.span.start, p.span.end));
    document.problems = problems;
    // What is wrong with the file as a whole is shown at its first name.
    let first = root.properties.first().map(|(key, _)| key.span);
    object(root, first.unwrap_or_default())
}

/// The table the header of `keys` begins; nothing when the name is taken.
fn place<'a>(root: &'a mut Map, array: bool, keys: &[Key], header: Span) -> Option<&'a mut Map> {
    let (last, before) = keys.split_last()?;
    let mut at = root;
    for key in before {
        at = at.table(key, How::Implied)?;
    }
    let new = || Map {
        span: header,
        ..Map::default()
    };
    let mark = last.span;
    if !at.index.contains_key(&last.name) {
        let node = if array {
            Node::Tables {
                mark,
                maps: Vec::new(),
            }
        } else {
            Node::Table {
                how: How::Implied,
                mark,
                map: new(),
            }
        };
        at.put(last, node);
    }
    match at.get(&last.name)? {
        Node::Tables { maps, .. } if array => {
            maps.push((mark, new()));
            maps.last_mut().map(|(_, map)| map)
        }
        Node::Table { how, map, .. } if !array && *how == How::Implied => {
            *how = How::Header;
            Some(map)
        }
        _ => None,
    }
}

/// The value at `path` in `root`.
pub fn follow<'a>(root: &'a Instance, path: &[Step]) -> Option<&'a Instance> {
    path.iter()
        .try_fold(root, |at, step| match (step, &at.kind) {
            (Step::Key(name), Given::Object(properties)) => {
                Some(&properties.iter().find(|p| p.key == *name)?.value)
            }
            (Step::Item(index), Given::Array(items)) => items.get(*index),
            _ => None,
        })
}

/// The property the last step of `path` names.
pub fn property<'a>(root: &'a Instance, path: &[Step]) -> Option<&'a Property> {
    let (Step::Key(name), before) = path.split_last()? else {
        return None;
    };
    match &follow(root, before)?.kind {
        Given::Object(properties) => properties.iter().find(|p| p.key == *name),
        _ => None,
    }
}

#[cfg(test)]
#[path = "tree_test.rs"]
mod tests;
