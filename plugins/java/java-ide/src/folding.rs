//! Where a Java file folds: bodies and blocks between their braces, comments over several
//! lines, and a run of imports.

use devforge_java_syntax::kinds::{BLOCK_COMMENT, DOC_COMMENT, IMPORT_DECL, L_CURLY, R_CURLY};
use devforge_syntax::{NodeOrToken, SyntaxNode, TextRange};

use crate::{Span, trimmed};

/// The folds of the file under `root`, in order of their start; only those over more than
/// one line. A braced fold ends before its `}`, which stays in sight.
pub fn folds(root: &SyntaxNode) -> Vec<Span> {
    // Where the line breaks are: a fold is over more than one line if one lies inside it.
    let breaks: Vec<u32> = root
        .text()
        .match_indices('\n')
        .filter_map(|(at, _)| u32::try_from(at).ok())
        .collect();
    let multiline = |range: TextRange| {
        let first = breaks.partition_point(|&at| at < range.start().raw());
        breaks.get(first).is_some_and(|&at| at < range.end().raw())
    };
    let mut folds = Vec::new();
    // The `{`s not closed yet, with the node holding each; a `}` closes the nearest `{` of its
    // own node, and those above it were left open.
    let mut open: Vec<(SyntaxNode, TextRange)> = Vec::new();
    for element in root.descendants_with_tokens() {
        let token = match element {
            NodeOrToken::Node(node) => {
                if let Some(run) = import_run(&node).filter(|r| multiline(*r)) {
                    folds.push(run.into());
                }
                continue;
            }
            NodeOrToken::Token(token) => token,
        };
        match token.kind() {
            BLOCK_COMMENT | DOC_COMMENT if multiline(token.text_range()) => {
                folds.push(token.text_range().into());
            }
            L_CURLY => open.push((token.parent(), token.text_range())),
            R_CURLY => {
                let parent = token.parent();
                if let Some(at) = open.iter().rposition(|(node, _)| *node == parent) {
                    let range = TextRange::new(open[at].1.start(), token.text_range().start());
                    open.truncate(at);
                    if multiline(range) {
                        folds.push(range.into());
                    }
                }
            }
            _ => {}
        }
    }
    folds.sort();
    folds
}

/// The range of the imports from `node` on, if `node` starts a run of two or more.
fn import_run(node: &SyntaxNode) -> Option<TextRange> {
    let is_import = |n: &SyntaxNode| n.kind() == IMPORT_DECL;
    if !is_import(node) || node.prev_sibling().is_some_and(|p| is_import(&p)) {
        return None;
    }
    let mut last = node.next_sibling().filter(is_import)?;
    while let Some(next) = last.next_sibling().filter(is_import) {
        last = next;
    }
    Some(trimmed(node)?.cover(trimmed(&last)?))
}

#[cfg(test)]
#[path = "folding_test.rs"]
mod tests;
