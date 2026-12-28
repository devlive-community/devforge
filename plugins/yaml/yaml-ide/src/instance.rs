//! A YAML document as schema validation sees it, built from the syntax tree: plain scalars as
//! the core schema reads them, aliases as what their anchors stand for, merged keys (`<<`) as
//! keys of the mapping itself. What a custom tag makes of a value is not known, so that value
//! is not checked.

use std::collections::HashMap;

use devforge_json_schema::{Instance, Kind, Property, Span};
use devforge_syntax::SyntaxNode;
use devforge_yaml_syntax::kinds::{
    ALIAS, ALIAS_NODE, ANCHOR, BLOCK_MAPPING, BLOCK_SCALAR, BLOCK_SEQUENCE, DOCUMENT,
    DOUBLE_QUOTED, FLOW_MAPPING, FLOW_PAIR, FLOW_SEQUENCE, MAPPING_ENTRY, SCALAR, SEQUENCE_ITEM,
    SINGLE_QUOTED, TAG,
};

use crate::{content, key_and_value, plain_style, scalar_text, tokens};

/// How deep values nest at most before the rest is left out.
const MAX_DEPTH: usize = 500;

type Anchors = HashMap<String, Instance>;

fn span(node: &SyntaxNode) -> Span {
    let range = node.text_range();
    Span::new(range.start().into(), range.end().into())
}

/// The value of each document of the file that holds one.
pub fn documents(root: &SyntaxNode) -> Vec<Instance> {
    root.children()
        .filter(|node| node.kind() == DOCUMENT)
        .filter_map(|document| {
            let value = content(&document)?;
            Some(build(&value, None, 0, &mut Anchors::new()))
        })
        .collect()
}

/// `value` shown at `at` wherever it has a problem: what an alias stands for is written
/// elsewhere.
fn moved(mut value: Instance, at: Span) -> Instance {
    value.span = at;
    value.mark = at;
    match &mut value.kind {
        Kind::Array(items) => {
            for item in items {
                *item = moved(std::mem::replace(item, nothing(at)), at);
            }
        }
        Kind::Object(properties) => {
            for property in properties {
                property.key_span = at;
                property.value = moved(std::mem::replace(&mut property.value, nothing(at)), at);
            }
        }
        _ => {}
    }
    value
}

fn nothing(at: Span) -> Instance {
    Instance {
        span: at,
        mark: at,
        kind: Kind::Null,
    }
}

/// The instance of `node`; `key` is the key it is the value of, where problems with a whole
/// mapping or sequence are shown.
fn build(node: &SyntaxNode, key: Option<Span>, depth: usize, anchors: &mut Anchors) -> Instance {
    let whole = span(node);
    let mut mark = Span::new(whole.start, whole.end.min(whole.start + 1));
    let mut kind = Kind::Invalid;
    if depth < MAX_DEPTH {
        match node.kind() {
            BLOCK_MAPPING | FLOW_MAPPING => {
                let properties = mapping(node, depth, anchors);
                // A mapping without brackets has nothing of its own to show but its first key.
                if node.kind() == BLOCK_MAPPING
                    && let Some(first) = properties.first()
                {
                    mark = first.key_span;
                }
                kind = Kind::Object(properties);
            }
            BLOCK_SEQUENCE => {
                let items = node.children().filter(|c| c.kind() == SEQUENCE_ITEM);
                let items = items.map(|item| match item.children().next() {
                    Some(value) => build(&value, None, depth + 1, anchors),
                    None => nothing(span(&item)),
                });
                kind = Kind::Array(items.collect());
            }
            FLOW_SEQUENCE => {
                let items = node.children().map(|item| match item.kind() {
                    // `[a: 1]` holds a mapping of one entry.
                    FLOW_PAIR => Instance {
                        span: span(&item),
                        mark: span(&item),
                        kind: Kind::Object(property(&item, depth, anchors).into_iter().collect()),
                    },
                    _ => build(&item, None, depth + 1, anchors),
                });
                kind = Kind::Array(items.collect());
            }
            SCALAR => {
                mark = whole;
                kind = scalar(node);
            }
            ALIAS_NODE => {
                let name = tokens(node).find(|token| token.kind() == ALIAS);
                let value = name.and_then(|name| anchors.get(&name.text()[1..]).cloned());
                return value.map_or_else(
                    || Instance {
                        span: whole,
                        mark: whole,
                        kind: Kind::Invalid,
                    },
                    |value| moved(value, whole),
                );
            }
            _ => {}
        }
    }
    let tag = tokens(node).find(|token| token.kind() == TAG);
    if let Some(tag) = tag
        && !matches!(tag.text(), "!!map" | "!!seq")
    {
        kind = match (tag.text(), node.kind()) {
            ("!!str" | "!", SCALAR) => Kind::String(string(node)),
            _ => Kind::Invalid,
        };
    }
    let collection = matches!(kind, Kind::Object(_) | Kind::Array(_));
    let value = Instance {
        span: whole,
        mark: key.filter(|_| collection).unwrap_or(mark),
        kind,
    };
    if let Some(anchor) = tokens(node).find(|token| token.kind() == ANCHOR) {
        anchors.insert(anchor.text()[1..].to_string(), value.clone());
    }
    value
}

fn property(entry: &SyntaxNode, depth: usize, anchors: &mut Anchors) -> Option<Property> {
    let (key, value) = key_and_value(entry);
    let key = key?;
    let key_span = tokens(&key)
        .filter(|token| !matches!(token.kind(), ANCHOR | TAG))
        .map(|token| token.text_range())
        .reduce(|a, b| a.cover(b))
        .map_or_else(
            || span(&key),
            |range| Span::new(range.start().into(), range.end().into()),
        );
    let name = scalar_text(&key)?;
    let value = match value {
        Some(value) => build(&value, Some(key_span), depth + 1, anchors),
        None => nothing(key_span),
    };
    Some(Property {
        key: name,
        key_span,
        value,
    })
}

fn mapping(node: &SyntaxNode, depth: usize, anchors: &mut Anchors) -> Vec<Property> {
    let mut own: Vec<Property> = Vec::new();
    let mut merged: Vec<Property> = Vec::new();
    for child in node.children() {
        let found = match child.kind() {
            MAPPING_ENTRY | FLOW_PAIR => property(&child, depth, anchors),
            // `{a}` is a key without a value.
            SCALAR => scalar_text(&child).map(|key| Property {
                key,
                key_span: span(&child),
                value: nothing(span(&child)),
            }),
            _ => None,
        };
        let Some(found) = found else { continue };
        if found.key != "<<" {
            own.push(found);
            continue;
        }
        match found.value.kind {
            Kind::Object(properties) => merged.extend(properties),
            Kind::Array(items) => merged.extend(items.into_iter().flat_map(|i| match i.kind {
                Kind::Object(properties) => properties,
                _ => Vec::new(),
            })),
            _ => {}
        }
    }
    // The mapping's own keys win, and among those merged the first.
    for property in merged {
        if own.iter().all(|known| known.key != property.key) {
            own.push(property);
        }
    }
    own
}

fn scalar(node: &SyntaxNode) -> Kind {
    let quoted =
        tokens(node).any(|t| matches!(t.kind(), SINGLE_QUOTED | DOUBLE_QUOTED | BLOCK_SCALAR));
    if quoted {
        return Kind::String(string(node));
    }
    let Some(text) = scalar_text(node) else {
        return Kind::Null;
    };
    match plain_style(&text) {
        "number" => number(&text).map_or(Kind::Invalid, Kind::Number),
        "keyword" => match text.as_str() {
            "true" | "True" | "TRUE" => Kind::Bool(true),
            "false" | "False" | "FALSE" => Kind::Bool(false),
            _ => Kind::Null,
        },
        _ => Kind::String(text),
    }
}

/// A number of the core schema; nothing for the infinite ones, which JSON has no word for.
fn number(text: &str) -> Option<f64> {
    let (sign, body) = match text.strip_prefix('-') {
        Some(body) => (-1.0, body),
        None => (1.0, text.strip_prefix('+').unwrap_or(text)),
    };
    let radix = |digits: &str, radix: u32| {
        digits
            .chars()
            .map(|c| c.to_digit(radix).map(f64::from))
            .try_fold(0.0, |sum, digit| Some(sum * f64::from(radix) + digit?))
    };
    let value = if let Some(hex) = body.strip_prefix("0x") {
        radix(hex, 16)
    } else if let Some(octal) = body.strip_prefix("0o") {
        radix(octal, 8)
    } else if body.ends_with(|c: char| c.is_ascii_alphabetic()) {
        None
    } else {
        body.parse().ok()
    };
    value.map(|value: f64| sign * value)
}

/// The text a scalar stands for, whatever way it is written.
fn string(node: &SyntaxNode) -> String {
    let block = tokens(node).find(|token| token.kind() == BLOCK_SCALAR);
    let Some(block) = block else {
        return scalar_text(node).unwrap_or_default();
    };
    let mut lines = block.text().lines();
    let folded = lines.next().is_some_and(|head| head.starts_with('>'));
    let lines: Vec<&str> = lines.collect();
    let indent = lines
        .iter()
        .filter(|line| !line.trim().is_empty())
        .map(|line| line.len() - line.trim_start().len())
        .min()
        .unwrap_or(0);
    let lines: Vec<&str> = lines
        .iter()
        .map(|line| line.get(indent..).unwrap_or(""))
        .collect();
    let text = lines.join(if folded { " " } else { "\n" });
    format!("{}\n", text.trim_end())
}

#[cfg(test)]
#[path = "instance_test.rs"]
mod tests;
