//! Problems: the parser's, each placed on what it is about with the name it concerns, and
//! those the tree shows: an element left open, a second root element, text outside the root,
//! an attribute given twice.

use std::collections::{BTreeMap, HashSet};

use devforge_parser_kit::SyntaxError;
use devforge_syntax::{NodeOrToken, SyntaxKind, SyntaxNode, SyntaxToken, TextSize};
use devforge_xml_syntax::kinds::{
    ATTR_VALUE, ATTRIBUTE, CDATA, CHAR_REF, COMMENT, DOCTYPE, DOCUMENT, ELEMENT, END_TAG,
    ENTITY_REF, NAME, PI, START_TAG, TEXT,
};
use serde_json::Value;

use crate::{Diagnostic, Span, at, child_token, name_of};

pub(crate) fn problems(text: &str, root: &SyntaxNode, errors: &[SyntaxError]) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    for error in errors {
        // An element left open is found on the tree, where its start tag is.
        if error.code != "xml.unclosed" {
            out.push(parse_problem(text, root, error));
        }
    }
    let mut roots = 0;
    for element in root.descendants() {
        match element.kind() {
            ELEMENT => {
                let tag = element.first_child();
                let name = tag.as_ref().and_then(name_of);
                let open = tag.as_ref().is_some_and(|t| t.kind() == START_TAG)
                    && element.last_child().is_none_or(|c| c.kind() != END_TAG);
                if let (true, Some(name)) = (open, &name) {
                    out.push(named(text, name, "xml.unclosed", name.text()));
                }
                if element.parent().is_some_and(|p| p.kind() == DOCUMENT) {
                    roots += 1;
                    if let (true, Some(name)) = (roots > 1, &name) {
                        out.push(diagnostic(text, span(name), "xml.multiple-roots", None));
                    }
                }
            }
            START_TAG | devforge_xml_syntax::kinds::EMPTY_TAG => {
                let mut seen = HashSet::new();
                for attribute in element.children().filter(|c| c.kind() == ATTRIBUTE) {
                    if let Some(name) = child_token(&attribute, NAME)
                        && !seen.insert(name.text().to_string())
                    {
                        out.push(named(text, &name, "xml.duplicate-attribute", name.text()));
                    }
                }
            }
            _ => {}
        }
    }
    for token in root
        .children_with_tokens()
        .filter_map(NodeOrToken::into_token)
    {
        if matches!(token.kind(), TEXT | ENTITY_REF | CHAR_REF | CDATA) {
            let whole = span(&token);
            let inner = crate::trimmed(text, whole);
            out.push(diagnostic(text, inner, "xml.text-outside-root", None));
        }
    }
    out
}

fn parse_problem(text: &str, root: &SyntaxNode, error: &SyntaxError) -> Diagnostic {
    let offset = error.offset;
    let point = Span {
        start: at(offset),
        end: at(offset),
    };
    let token = token_at(root, offset);
    let before = before(root, offset);
    let found = match error.code {
        "xml.unexpected-close" => token.as_ref().and_then(|t| {
            let tag = t.parent_ancestors(END_TAG)?;
            let name = name_of(&tag)?;
            Some((span_node(&tag), Some(name.text().to_string())))
        }),
        "xml.tag-unterminated" => before.as_ref().and_then(|t| {
            let tag = t
                .parent()
                .ancestors()
                .find(|n| matches!(n.kind(), START_TAG | END_TAG))?;
            let name = name_of(&tag)?;
            Some((span(&name), Some(name.text().to_string())))
        }),
        "xml.attribute-value-missing" => before.as_ref().and_then(|t| {
            let attribute = t.parent_ancestors(ATTRIBUTE)?;
            let name = child_token(&attribute, NAME)?;
            Some((span(&name), Some(name.text().to_string())))
        }),
        "xml.attribute-unterminated" => {
            token.as_ref().filter(|t| t.kind() == ATTR_VALUE).map(|t| {
                let name = t
                    .parent_ancestors(ATTRIBUTE)
                    .and_then(|a| child_token(&a, NAME))
                    .map(|n| n.text().to_string());
                (span(t), name)
            })
        }
        "xml.comment-unterminated"
        | "xml.cdata-unterminated"
        | "xml.instruction-unterminated"
        | "xml.declaration-unterminated" => token
            .as_ref()
            .filter(|t| matches!(t.kind(), COMMENT | CDATA | PI | DOCTYPE))
            .map(|t| {
                // The opening only: an unclosed comment may run to the end of the file.
                let whole = span(t);
                let opening = match t.kind() {
                    COMMENT => 4,
                    CDATA => 9,
                    _ => 2,
                };
                let end = (whole.start + opening).min(whole.end);
                (
                    Span {
                        start: whole.start,
                        end,
                    },
                    None,
                )
            }),
        "xml.unexpected-character" => token.as_ref().map(|t| (span(t), None)),
        "xml.end-tag-extra" | "xml.attribute-name-expected" => token.as_ref().and_then(|t| {
            let error = t
                .parent()
                .ancestors()
                .find(|n| n.kind() == SyntaxKind::ERROR)?;
            Some((span_node(&error), None))
        }),
        _ => None,
    };
    let (range, name) = found.unwrap_or((point, None));
    diagnostic(text, range, error.code, name)
}

trait Ancestor {
    fn parent_ancestors(&self, kind: SyntaxKind) -> Option<SyntaxNode>;
}

impl Ancestor for SyntaxToken {
    fn parent_ancestors(&self, kind: SyntaxKind) -> Option<SyntaxNode> {
        self.parent().ancestors().find(|n| n.kind() == kind)
    }
}

/// The token that starts at `offset`, or covers it.
fn token_at(root: &SyntaxNode, offset: TextSize) -> Option<SyntaxToken> {
    root.token_at_offset(offset).right_biased()
}

/// The last token before `offset` that is not trivia.
fn before(root: &SyntaxNode, offset: TextSize) -> Option<SyntaxToken> {
    let mut token = root.token_at_offset(offset).left_biased()?;
    if token.text_range().start() >= offset {
        token = token.prev_token()?;
    }
    while matches!(
        token.kind(),
        devforge_xml_syntax::kinds::WHITESPACE | COMMENT
    ) {
        token = token.prev_token()?;
    }
    Some(token)
}

fn span(token: &SyntaxToken) -> Span {
    Span::of(token.text_range())
}

fn span_node(node: &SyntaxNode) -> Span {
    Span::of(node.text_range())
}

fn named(text: &str, token: &SyntaxToken, key: &'static str, name: &str) -> Diagnostic {
    diagnostic(text, span(token), key, Some(name.to_string()))
}

fn diagnostic(text: &str, range: Span, key: &'static str, name: Option<String>) -> Diagnostic {
    let mut params = BTreeMap::new();
    if let Some(name) = name {
        params.insert("name".to_string(), Value::String(name));
    }
    // An empty range still shows: it takes the character after it, if there is one.
    let end = if range.start == range.end {
        text[range.start..]
            .chars()
            .next()
            .map_or(range.start, |c| range.start + c.len_utf8())
    } else {
        range.end
    };
    Diagnostic {
        start: range.start,
        end,
        severity: "error",
        key,
        params,
    }
}
