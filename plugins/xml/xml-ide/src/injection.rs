//! Pieces of other languages in an XML file, where injectors ask for them (see the platform's
//! point `languageInjector`). The places an XML file offers:
//!
//! - `element`: what the elements `pattern` names hold, as `<root element>/<element>`
//!   (`mapper/select`), at any depth. The pieces are the element's text and what its `CDATA`
//!   sections hold, that of the elements inside it as well, except of those injected
//!   themselves. Tags, comments and references are left out, with a space in their place.

use devforge_syntax::{NodeOrToken, SyntaxNode};
use devforge_xml_syntax::kinds::{CDATA, ELEMENT, TEXT, WHITESPACE};
use serde::{Deserialize, Serialize};

use crate::{Span, name_of};

/// What an injector asks of the file.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Injector {
    pub language: String,
    pub place: String,
    #[serde(default)]
    pub pattern: Option<String>,
}

/// A piece of another language: the text of `pieces` with `separator` between them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Injection {
    pub language: String,
    pub pieces: Vec<Span>,
    pub separator: &'static str,
}

fn tag_name(element: &SyntaxNode) -> Option<String> {
    let name = name_of(&element.first_child()?)?;
    Some(name.text().to_string())
}

/// The injections `injectors` ask for in the tree `root`.
pub fn injections(root: &SyntaxNode, injectors: &[Injector]) -> Vec<Injection> {
    let Some(document) = root
        .children()
        .find(|n| n.kind() == ELEMENT)
        .and_then(|n| tag_name(&n))
    else {
        return Vec::new();
    };
    let wanted: Vec<(&str, &str)> = injectors
        .iter()
        .filter(|i| i.place == "element")
        .filter_map(|i| {
            let (root, element) = i.pattern.as_deref()?.split_once('/')?;
            (root == document).then_some((element, i.language.as_str()))
        })
        .collect();
    if wanted.is_empty() {
        return Vec::new();
    }
    let language = |element: &SyntaxNode| {
        let name = tag_name(element)?;
        let (_, language) = wanted.iter().find(|(wanted, _)| *wanted == name)?;
        Some(*language)
    };
    root.descendants()
        .filter(|n| n.kind() == ELEMENT)
        .filter_map(|element| {
            let own = language(&element)?;
            let pieces = pieces(&element, |inner| language(inner).is_some());
            (!pieces.is_empty()).then(|| Injection {
                language: own.to_string(),
                pieces,
                separator: " ",
            })
        })
        .collect()
}

/// The text `element` holds, but for the elements inside it that are `apart`.
fn pieces(element: &SyntaxNode, apart: impl Fn(&SyntaxNode) -> bool) -> Vec<Span> {
    let mut pieces: Vec<Span> = Vec::new();
    // What is left to read, the next last. White space inside a tag is no text.
    let held = |node: &SyntaxNode| {
        let mut held: Vec<_> = node.children_with_tokens().collect();
        held.reverse();
        held
    };
    let mut left = held(element);
    while let Some(next) = left.pop() {
        let token = match next {
            NodeOrToken::Node(node) => {
                if node.kind() == ELEMENT && !apart(&node) {
                    left.extend(held(&node));
                }
                continue;
            }
            NodeOrToken::Token(token) => token,
        };
        let whole = Span::of(token.text_range());
        let span = match token.kind() {
            TEXT | WHITESPACE => whole,
            CDATA => Span {
                start: whole.start + "<![CDATA[".len(),
                end: whole.end - if token.text().ends_with("]]>") { 3 } else { 0 },
            },
            _ => continue,
        };
        if span.start >= span.end {
            continue;
        }
        match pieces.last_mut() {
            Some(last) if last.end == span.start => last.end = span.end,
            _ => pieces.push(span),
        }
    }
    pieces
}

#[cfg(test)]
#[path = "injection_test.rs"]
mod tests;
