//! Which brackets of a Java file pair up, as the tree reads them: a bracket in a string or a
//! comment pairs with nothing, and `<` `>` pair only around type arguments and parameters.

use devforge_java_syntax::kinds::{
    L_ANGLE, L_BRACK, L_CURLY, L_PAREN, R_ANGLE, R_BRACK, R_CURLY, R_PAREN, TYPE_ARGS, TYPE_PARAMS,
};
use devforge_syntax::{SyntaxKind, SyntaxNode, SyntaxToken};

use crate::{Pair, child_tokens};

/// The pairs of brackets under `root`, in order of their opening bracket. A bracket the parser
/// found no partner for (a missing `)`) pairs with nothing.
pub fn pairs(root: &SyntaxNode) -> Vec<Pair> {
    let mut pairs = Vec::new();
    for node in root.descendants() {
        let angles = matches!(node.kind(), TYPE_ARGS | TYPE_PARAMS);
        let mut open: Vec<SyntaxToken> = Vec::new();
        for token in child_tokens(&node) {
            let kind = token.kind();
            if is_open(kind, angles) {
                open.push(token);
            } else if let Some(opener) = closes(kind, angles) {
                // A closer pairs with the nearest opener of its kind; openers of other kinds
                // above it were left open.
                if let Some(at) = open.iter().rposition(|t| t.kind() == opener) {
                    let first = open[at].text_range();
                    open.truncate(at);
                    pairs.push(Pair {
                        open: first.into(),
                        close: token.text_range().into(),
                    });
                }
            }
        }
    }
    pairs.sort_by_key(|pair| pair.open);
    pairs
}

fn is_open(kind: SyntaxKind, angles: bool) -> bool {
    matches!(kind, L_PAREN | L_BRACK | L_CURLY) || (angles && kind == L_ANGLE)
}

/// The opening kind `kind` closes, if it is a closing bracket.
fn closes(kind: SyntaxKind, angles: bool) -> Option<SyntaxKind> {
    match kind {
        R_PAREN => Some(L_PAREN),
        R_BRACK => Some(L_BRACK),
        R_CURLY => Some(L_CURLY),
        R_ANGLE if angles => Some(L_ANGLE),
        _ => None,
    }
}

#[cfg(test)]
#[path = "braces_test.rs"]
mod tests;
