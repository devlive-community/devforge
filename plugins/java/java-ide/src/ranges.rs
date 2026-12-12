//! The ranges a selection grows through in a Java file: every syntax node of more than one
//! token without the comments and whitespace at its ends, what lies between a pair of
//! brackets, and a string with and without its quotes. The editor adds the word and the whole
//! text.

use devforge_java_syntax::kinds::{STRING_LITERAL, TEXT_BLOCK};
use devforge_syntax::{NodeOrToken, SyntaxNode, TextRange, TextSize, WalkEvent};

use crate::{Pair, Span, is_trivia};

/// The selection ranges of the file under `root`, sorted, each once; `pairs` are its brackets.
pub fn ranges(root: &SyntaxNode, pairs: &[Pair]) -> Vec<Span> {
    let text = root.text();
    let mut ranges: Vec<Span> = Vec::new();
    // One walk, however deep the tree: each open node waits for its first token (those waiting
    // are the top `waiting` of the stack); on leaving, the last token seen is its last.
    let mut first: Vec<Option<TextSize>> = Vec::new();
    let mut waiting = 0;
    let mut last = TextRange::default();
    for event in root.preorder_with_tokens() {
        match event {
            WalkEvent::Enter(NodeOrToken::Node(_)) => {
                first.push(None);
                waiting += 1;
            }
            WalkEvent::Leave(NodeOrToken::Node(_)) => match first.pop().flatten() {
                // A node of one token adds nothing: the editor selects words itself, and a
                // string's ranges come with its token.
                Some(start) if start != last.start() => {
                    ranges.push(TextRange::new(start, last.end()).into());
                }
                Some(_) => {}
                None => waiting -= 1,
            },
            WalkEvent::Enter(NodeOrToken::Token(token)) if !is_trivia(token.kind()) => {
                let range = token.text_range();
                let len = first.len();
                first[len - waiting..].fill(Some(range.start()));
                waiting = 0;
                last = range;
                let quotes = match token.kind() {
                    STRING_LITERAL => 1,
                    TEXT_BLOCK => 3,
                    _ => 0,
                };
                if quotes > 0 {
                    ranges.push(range.into());
                }
                if quotes > 0 && range.len() >= TextSize::new(2 * quotes) {
                    let inner = TextRange::new(
                        range.start() + TextSize::new(quotes),
                        range.end() - TextSize::new(quotes),
                    );
                    ranges.push(inner.into());
                }
            }
            _ => {}
        }
    }
    for pair in pairs {
        // Between the brackets, without the whitespace next to them.
        let inside = &text[pair.open.end as usize..pair.close.start as usize];
        let lead = inside.len() - inside.trim_start().len();
        let trail = inside.len() - inside.trim_end().len();
        if lead + trail < inside.len() {
            ranges.push(Span {
                start: pair.open.end + lead as u32,
                end: pair.close.start - trail as u32,
            });
        }
    }
    ranges.sort();
    ranges.dedup();
    ranges
}

#[cfg(test)]
#[path = "ranges_test.rs"]
mod tests;
