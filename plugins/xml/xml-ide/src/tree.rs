//! The elements of an XML document with their names resolved, for what looks at the meaning of
//! a document rather than at its text.

use std::collections::BTreeMap;
use std::sync::Arc;

use devforge_syntax::{NodeOrToken, SyntaxNode};
use devforge_xml_syntax::kinds::{
    ATTR_VALUE, ATTRIBUTE, CDATA, CHAR_REF, ELEMENT, END_TAG, ENTITY_REF, NAME, TEXT,
};

use crate::{Span, child_token, name_of, trimmed};

/// Elements deeper than this are left out.
const DEPTH: usize = 200;

/// The namespaces prefixes stand for; the empty prefix for the default one.
pub type Scope = Arc<BTreeMap<String, String>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attribute {
    /// As written, with its prefix.
    pub name: String,
    pub name_span: Span,
    pub value: String,
    /// The value between its quotes.
    pub value_span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Element {
    /// The name without its prefix, and the namespace it is of; empty for none.
    pub name: String,
    pub uri: String,
    pub name_span: Span,
    /// Where its end tag names it.
    pub end_span: Option<Span>,
    pub attributes: Vec<Attribute>,
    pub children: Vec<Element>,
    /// The text it holds itself, and where the first of it is.
    pub text: String,
    pub text_span: Span,
    pub scope: Scope,
}

impl Element {
    /// The value of the attribute `name`, as written.
    pub fn attribute(&self, name: &str) -> Option<&str> {
        self.attribute_of(name).map(|a| a.value.as_str())
    }

    pub fn attribute_of(&self, name: &str) -> Option<&Attribute> {
        self.attributes.iter().find(|a| a.name == name)
    }
}

/// `name` as its prefix (empty for none) and the rest.
pub fn split(name: &str) -> (&str, &str) {
    name.split_once(':').unwrap_or(("", name))
}

/// The namespaces in sight below an element with the attributes `declared`.
pub fn scope_with<'a>(outer: &Scope, declared: impl Iterator<Item = (&'a str, &'a str)>) -> Scope {
    let mut scope = Arc::clone(outer);
    for (name, value) in declared {
        let prefix = match name.strip_prefix("xmlns") {
            Some("") => "",
            Some(rest) if rest.starts_with(':') => &rest[1..],
            _ => continue,
        };
        Arc::make_mut(&mut scope).insert(prefix.to_string(), value.to_string());
    }
    scope
}

/// The namespace of an element or type named `name`.
pub fn namespace<'a>(scope: &'a Scope, name: &str) -> &'a str {
    scope.get(split(name).0).map_or("", String::as_str)
}

/// `raw` with its references replaced; those that are not known stay.
pub fn unescape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest.find(';').filter(|end| *end < 12);
        let found = end.and_then(|end| {
            let known = match &rest[1..end] {
                "lt" => Some('<'),
                "gt" => Some('>'),
                "amp" => Some('&'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                other => {
                    let number = other.strip_prefix('#')?;
                    let code = match number.strip_prefix(['x', 'X']) {
                        Some(hex) => u32::from_str_radix(hex, 16),
                        None => number.parse(),
                    };
                    code.ok().and_then(char::from_u32)
                }
            };
            known.map(|c| (c, end))
        });
        match found {
            Some((c, end)) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The root element of `text`; none when it has none.
pub fn parse(text: &str) -> Option<Element> {
    let root = devforge_xml_parser::parse(text).syntax();
    let element = root.children().find(|n| n.kind() == ELEMENT)?;
    read(text, &element, &Scope::default(), 0)
}

fn read(text: &str, node: &SyntaxNode, outer: &Scope, depth: usize) -> Option<Element> {
    let tag = node.first_child()?;
    let name = name_of(&tag)?;
    let attributes: Vec<Attribute> = tag
        .children()
        .filter(|child| child.kind() == ATTRIBUTE)
        .filter_map(|attribute| {
            let name = child_token(&attribute, NAME)?;
            let value = child_token(&attribute, ATTR_VALUE)?;
            let whole = Span::of(value.text_range());
            let closed = whole.end - whole.start >= 2 && value.text().ends_with(['"', '\'']);
            let value_span = Span {
                start: whole.start + 1,
                end: whole.end - usize::from(closed),
            };
            Some(Attribute {
                name: name.text().to_string(),
                name_span: Span::of(name.text_range()),
                value: unescape(&text[value_span.start..value_span.end.max(value_span.start)]),
                value_span,
            })
        })
        .collect();
    let named = |a: &'_ Attribute| (a.name.clone(), a.value.clone());
    let named: Vec<(String, String)> = attributes.iter().map(named).collect();
    let scope = scope_with(outer, named.iter().map(|(n, v)| (n.as_str(), v.as_str())));
    let mut children = Vec::new();
    let mut held = String::new();
    let mut text_span = Span { start: 0, end: 0 };
    for child in node.children_with_tokens() {
        match child {
            NodeOrToken::Node(child) if child.kind() == ELEMENT && depth < DEPTH => {
                children.extend(read(text, &child, &scope, depth + 1));
            }
            NodeOrToken::Token(token)
                if matches!(token.kind(), TEXT | CDATA | ENTITY_REF | CHAR_REF) =>
            {
                let raw = token.text();
                let inner = raw
                    .strip_prefix("<![CDATA[")
                    .map(|inner| inner.strip_suffix("]]>").unwrap_or(inner));
                if held.trim().is_empty() {
                    text_span = trimmed(text, Span::of(token.text_range()));
                }
                match inner {
                    Some(inner) => held.push_str(inner),
                    None => held.push_str(&unescape(raw)),
                }
            }
            _ => {}
        }
    }
    let end = node.last_child().filter(|c| c.kind() == END_TAG);
    let end = end.as_ref().and_then(name_of);
    let written = name.text().to_string();
    Some(Element {
        name: split(&written).1.to_string(),
        uri: namespace(&scope, &written).to_string(),
        name_span: Span::of(name.text_range()),
        end_span: end.map(|name| Span::of(name.text_range())),
        attributes,
        children,
        text: held.trim().to_string(),
        text_span,
        scope,
    })
}

#[cfg(test)]
#[path = "tree_test.rs"]
mod tests;
