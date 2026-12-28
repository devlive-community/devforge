//! Where the caret stands in a YAML file, for what a schema offers there. While one types, the
//! file has no value yet at that place, or reads as something else; so a mark is put there
//! and the text read again, which says where the mark ended up.

use devforge_json_schema::{Instance, Marked, Span, Step};
use devforge_syntax::{SyntaxNode, SyntaxToken, TextSize};
use devforge_yaml_syntax::kinds::{
    ALIAS, ANCHOR, BLOCK_SCALAR, COMMENT, DOUBLE_QUOTED, FLOW_MAPPING, FLOW_SEQUENCE, PLAIN,
    SINGLE_QUOTED,
};

use crate::instance::documents;

/// What stands for the text to come: a character no file has.
const MARK: &str = "\u{e000}";

/// The place at an offset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// What is typed there already.
    pub span: Span,
    /// The mapping a key can go into, with the keys it has.
    pub key: Option<(Vec<Step>, Vec<String>)>,
    /// Whether the key has its `:` already.
    pub followed: bool,
    /// The value that can stand there.
    pub value: Option<Vec<Step>>,
    /// Whether this is inside brackets, where line breaks mean nothing.
    pub flow: bool,
    /// How many columns the key is right of its line's indentation, after `- `.
    pub inset: usize,
}

fn text_size(offset: usize) -> Option<TextSize> {
    u32::try_from(offset).ok().map(TextSize::from)
}

/// The tokens that touch `offset`: one, or the two between which it is.
fn touching(root: &SyntaxNode, offset: usize) -> Option<Vec<SyntaxToken>> {
    let near = root.token_at_offset(text_size(offset)?);
    let mut found: Vec<SyntaxToken> = near.clone().left_biased().into_iter().collect();
    found.extend(
        near.right_biased()
            .filter(|token| Some(token) != found.first()),
    );
    Some(found)
}

fn token_span(token: &SyntaxToken) -> Span {
    let range = token.text_range();
    Span::new(range.start().into(), range.end().into())
}

/// The mark in `text` with `written` in place of `span`.
fn marked(text: &str, span: Span, written: &str) -> Option<Marked> {
    let edited = format!("{}{written}{}", &text[..span.start], &text[span.end..]);
    let root = devforge_yaml_parser::parse(&edited).syntax();
    documents(&root).iter().find_map(|value| value.marked(MARK))
}

/// The place at `offset` of `text`; nothing in comments, block scalars and longer texts.
pub fn at(text: &str, offset: usize) -> Option<Place> {
    let root = devforge_yaml_parser::parse(text).syntax();
    let near = touching(&root, offset)?;
    let mut span = Span::new(offset, offset);
    for token in &near {
        let here = token_span(token);
        match token.kind() {
            COMMENT if here.start < offset => return None,
            ANCHOR | ALIAS => return None,
            BLOCK_SCALAR if here.start < offset => {
                // After its lines, less indented, something new begins.
                let line = text[..offset].rfind('\n').map_or(0, |at| at + 1);
                let blank = text[line..offset].trim().is_empty();
                if offset < here.end || !blank {
                    return None;
                }
            }
            PLAIN | SINGLE_QUOTED | DOUBLE_QUOTED => span = here,
            _ => {}
        }
    }
    let line = text[..span.start].rfind('\n').map_or(0, |at| at + 1);
    let before = &text[line..span.start];
    let rest = text[span.end..].lines().next().unwrap_or("");
    let followed = rest.trim_start().starts_with(':');
    let flow = near.first().is_some_and(|token| {
        let mut node: Option<SyntaxNode> = Some(token.parent());
        while let Some(current) = node {
            if matches!(current.kind(), FLOW_MAPPING | FLOW_SEQUENCE)
                && usize::from(current.text_range().start()) < span.start
                && (offset < usize::from(current.text_range().end())
                    || !current.text().trim_end().ends_with([']', '}']))
            {
                return true;
            }
            node = current.parent();
        }
        false
    });
    let mut place = Place {
        span,
        key: None,
        followed,
        value: None,
        flow,
        inset: before.trim_start().chars().count(),
    };
    if before.ends_with([':', '-', '?']) {
        // These mean something only with a space after them.
        return None;
    }
    let of_key = before.trim_end().ends_with(':');
    if !of_key {
        let written = if followed {
            MARK.to_string()
        } else {
            format!("{MARK}: 0")
        };
        let found = marked(text, span, &written);
        place.key = found.and_then(|found| Some((found.path, found.beside?)));
    }
    let alone = place.key.as_ref().is_none_or(|(_, keys)| keys.is_empty());
    if !followed && alone {
        let found = marked(text, span, MARK).filter(|found| found.beside.is_none());
        place.value = found.map(|found| found.path);
    }
    (place.key.is_some() || place.value.is_some()).then_some(place)
}

/// The key or value that stands at `offset`, with its place.
pub fn standing(text: &str, offset: usize) -> Option<(Vec<Step>, Span)> {
    let root = devforge_yaml_parser::parse(text).syntax();
    documents(&root)
        .iter()
        .find_map(|value: &Instance| value.standing(offset))
}

/// The anchor the alias at `offset` names: the last of that name before it.
pub fn anchor(text: &str, offset: usize) -> Option<Span> {
    let root = devforge_yaml_parser::parse(text).syntax();
    let alias = touching(&root, offset)?
        .into_iter()
        .find(|token| token.kind() == ALIAS)?;
    let start = alias.text_range().start();
    root.descendants_with_tokens()
        .filter_map(devforge_syntax::NodeOrToken::into_token)
        .take_while(|token| token.text_range().start() < start)
        .filter(|token| token.kind() == ANCHOR && token.text()[1..] == alias.text()[1..])
        .last()
        .map(|token| token_span(&token))
}

#[cfg(test)]
#[path = "place_test.rs"]
mod tests;
