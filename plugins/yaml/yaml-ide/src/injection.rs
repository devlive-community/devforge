//! Pieces of other languages in a YAML file, where injectors ask for them (see the platform's
//! point `languageInjector`). The places a YAML file offers:
//!
//! - `value`: the scalar value of a mapping entry whose key matches `pattern` (`*` stands for
//!   any run of characters; no pattern matches every key). The piece is the scalar's text: a
//!   plain scalar as written, a quoted one inside its quotes (escapes as written), a block
//!   scalar's lines without their indentation.

use devforge_syntax::{NodeOrToken, SyntaxNode, SyntaxToken};
use devforge_yaml_syntax::kinds::{
    BLOCK_SCALAR, DOUBLE_QUOTED, FLOW_PAIR, MAPPING_ENTRY, PLAIN, SCALAR, SINGLE_QUOTED,
};
use serde::{Deserialize, Serialize};

use crate::{Span, key_and_value, scalar_text};

/// What an injector asks of the file.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Injector {
    pub language: String,
    pub place: String,
    #[serde(default)]
    pub pattern: Option<String>,
}

/// A piece of another language: the text of `pieces`, one after another.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Injection {
    pub language: String,
    pub pieces: Vec<Span>,
}

/// The injections `injectors` ask for in the tree `root` of `text`.
pub fn injections(text: &str, root: &SyntaxNode, injectors: &[Injector]) -> Vec<Injection> {
    let values: Vec<&Injector> = injectors.iter().filter(|i| i.place == "value").collect();
    if values.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for entry in root
        .descendants()
        .filter(|n| matches!(n.kind(), MAPPING_ENTRY | FLOW_PAIR))
    {
        let (Some(key), Some(value)) = key_and_value(&entry) else {
            continue;
        };
        if value.kind() != SCALAR {
            continue;
        }
        let Some(name) = scalar_text(&key) else {
            continue;
        };
        let Some(injector) = values
            .iter()
            .find(|i| i.pattern.as_deref().is_none_or(|p| matches(p, &name)))
        else {
            continue;
        };
        let pieces = pieces(text, &value);
        if !pieces.is_empty() {
            out.push(Injection {
                language: injector.language.clone(),
                pieces,
            });
        }
    }
    out
}

/// Whether `name` matches `pattern`, in which `*` stands for any run of characters.
pub fn matches(pattern: &str, name: &str) -> bool {
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or_default();
    let Some(mut rest) = name.strip_prefix(first) else {
        return false;
    };
    let parts: Vec<&str> = parts.collect();
    let Some((last, middle)) = parts.split_last() else {
        return rest.is_empty();
    };
    for part in middle {
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    rest.ends_with(last)
}

/// The text of a scalar, as pieces of `text`.
fn pieces(text: &str, scalar: &SyntaxNode) -> Vec<Span> {
    let tokens: Vec<SyntaxToken> = scalar
        .children_with_tokens()
        .filter_map(NodeOrToken::into_token)
        .filter(|t| {
            matches!(
                t.kind(),
                PLAIN | SINGLE_QUOTED | DOUBLE_QUOTED | BLOCK_SCALAR
            )
        })
        .collect();
    let (Some(first), Some(last)) = (tokens.first(), tokens.last()) else {
        return Vec::new();
    };
    let start = usize::from(first.text_range().start());
    match first.kind() {
        PLAIN => vec![Span {
            start,
            end: last.text_range().end().into(),
        }],
        SINGLE_QUOTED | DOUBLE_QUOTED => {
            let token = first.text();
            let quote = if first.kind() == SINGLE_QUOTED {
                '\''
            } else {
                '"'
            };
            let closed = token.len() >= 2 && token.ends_with(quote);
            let end = start + token.len() - usize::from(closed);
            vec![Span {
                start: start + 1,
                end,
            }]
        }
        _ => block_lines(text, start, first.text()),
    }
}

/// The lines of the block scalar `token` at `start`, after its header, without their
/// indentation.
fn block_lines(text: &str, start: usize, token: &str) -> Vec<Span> {
    let Some(header) = token.find('\n') else {
        return Vec::new();
    };
    let body = &token[header + 1..];
    let indent = body
        .split_inclusive('\n')
        .filter(|line| !line.trim().is_empty())
        .map(|line| line.len() - line.trim_start_matches(' ').len())
        .min()
        .unwrap_or(0);
    let mut out = Vec::new();
    let mut at = start + header + 1;
    for line in body.split_inclusive('\n') {
        let spaces = line.len() - line.trim_start_matches(' ').len();
        let from = at + spaces.min(indent);
        let to = at + line.len();
        if from < to && text.is_char_boundary(from) {
            out.push(Span {
                start: from,
                end: to,
            });
        }
        at = to;
    }
    out
}

#[cfg(test)]
#[path = "injection_test.rs"]
mod tests;
