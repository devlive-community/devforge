//! The document as schema validation sees it, built from the syntax tree.

use devforge_json_schema::{Instance, Kind, Property, Span};
use devforge_json_syntax::kinds::{ARRAY, LITERAL, MEMBER, NUMBER, OBJECT, STRING, WORD};
use devforge_syntax::{SyntaxNode, TextRange};

use crate::{member_key, member_value, text::unescape};

fn span(range: TextRange) -> Span {
    Span::new(range.start().into(), range.end().into())
}

/// The document's value; `None` when the file holds none. The root object's `"$schema"` is
/// left out: it names the schema rather than being checked by it.
pub(crate) fn root(file: &SyntaxNode) -> Option<Instance> {
    let value = file
        .children()
        .find(|n| matches!(n.kind(), OBJECT | ARRAY | LITERAL))?;
    let mut instance = build(&value, None, 0);
    if let Kind::Object(properties) = &mut instance.kind {
        properties.retain(|p| p.key != "$schema");
    }
    Some(instance)
}

/// The instance of `node`; `key` is the key it is the value of, where problems with a whole
/// object or array are shown.
fn build(node: &SyntaxNode, key: Option<Span>, depth: usize) -> Instance {
    let whole = span(node.text_range());
    // An object or array is marked at its key, or at its opening bracket.
    let bracket = node.first_token().map_or(whole, |t| span(t.text_range()));
    if depth > 1_000 {
        return Instance {
            span: whole,
            mark: bracket,
            kind: Kind::Invalid,
        };
    }
    match node.kind() {
        OBJECT => {
            let properties = node
                .children()
                .filter(|m| m.kind() == MEMBER)
                .filter_map(|member| {
                    let name = member.first_child()?;
                    let key_span = span(name.text_range());
                    let value = match member_value(&member) {
                        Some(value) => build(&value, Some(key_span), depth + 1),
                        None => Instance {
                            span: key_span,
                            mark: key_span,
                            kind: Kind::Invalid,
                        },
                    };
                    Some(Property {
                        key: member_key(&member)?,
                        key_span,
                        value,
                    })
                })
                .collect();
            Instance {
                span: whole,
                mark: key.unwrap_or(bracket),
                kind: Kind::Object(properties),
            }
        }
        ARRAY => {
            let items = node
                .children()
                .filter(|n| matches!(n.kind(), OBJECT | ARRAY | LITERAL))
                .map(|item| build(&item, None, depth + 1))
                .collect();
            Instance {
                span: whole,
                mark: key.unwrap_or(bracket),
                kind: Kind::Array(items),
            }
        }
        _ => {
            let kind = match node.first_token() {
                Some(token) if token.kind() == STRING => Kind::String(unescape(token.text())),
                Some(token) if token.kind() == NUMBER => token
                    .text()
                    .parse::<f64>()
                    .map_or(Kind::Invalid, Kind::Number),
                Some(token) if token.kind() == WORD => match token.text() {
                    "true" => Kind::Bool(true),
                    "false" => Kind::Bool(false),
                    "null" => Kind::Null,
                    _ => Kind::Invalid,
                },
                _ => Kind::Invalid,
            };
            Instance {
                span: whole,
                mark: whole,
                kind,
            }
        }
    }
}
