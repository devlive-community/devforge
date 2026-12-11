//! Running a grammar over lexed text.

use devforge_syntax::{GreenNode, GreenNodeBuilder, NodeCache, SyntaxKind, SyntaxNode, TextSize};

use crate::lexed::Lexed;
use crate::parser::Parser;
use crate::sink;

/// A trivia token waiting before a node starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Trivia<'a> {
    pub kind: SyntaxKind,
    pub text: &'a str,
}

/// What a language tells the parser kit: its trivia, and its brackets.
pub trait SyntaxRules {
    /// True for tokens the grammar never sees but the tree keeps: whitespace and comments.
    fn is_trivia(&self, kind: SyntaxKind) -> bool;

    /// How many of the trivia tokens right before a node of `kind` go into the node, counted
    /// from the end. By default none: trivia between nodes belongs to their parent. A language
    /// gives a declaration the comments written just above it.
    fn attached_trivia(&self, kind: SyntaxKind, trivia: &[Trivia<'_>]) -> usize {
        let _ = (kind, trivia);
        0
    }

    /// The language's bracket pairs, opening then closing, such as `(` `)` and `{` `}`. The
    /// parser pairs them up before the grammar runs, so recovery can skip a bracketed group
    /// whole and a block ends at its own closing bracket.
    fn brackets(&self) -> &[(SyntaxKind, SyntaxKind)] {
        &[]
    }
}

/// A problem in the text: a stable code, where it is, and the token that was expected there
/// when that is the problem (`syntax.expected`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyntaxError {
    pub code: &'static str,
    pub offset: TextSize,
    pub expected: Option<SyntaxKind>,
}

impl SyntaxError {
    /// Text order, and a fixed order among problems at the same place.
    pub(crate) fn order(&self, other: &Self) -> std::cmp::Ordering {
        (self.offset, self.code, self.expected).cmp(&(other.offset, other.code, other.expected))
    }
}

/// A parsed text: its tree and its problems.
#[derive(Debug, Clone)]
pub struct Parse {
    pub green: GreenNode,
    /// In text order.
    pub errors: Vec<SyntaxError>,
}

impl Parse {
    pub fn syntax(&self) -> SyntaxNode {
        SyntaxNode::new_root(self.green.clone())
    }
}

/// Parses `lexed` with `grammar` into a tree whose root is a `root` node.
///
/// The tree covers every byte of the text: significant tokens the grammar did not consume are
/// wrapped in an error node at the end (`syntax.unexpected`).
pub fn parse(
    lexed: &Lexed<'_>,
    rules: &impl SyntaxRules,
    root: SyntaxKind,
    grammar: impl FnOnce(&mut Parser<'_>),
) -> Parse {
    parse_with_cache(lexed, rules, root, grammar, &mut NodeCache::new())
}

/// [`parse`], sharing tokens and small nodes through `cache`.
pub fn parse_with_cache(
    lexed: &Lexed<'_>,
    rules: &impl SyntaxRules,
    root: SyntaxKind,
    grammar: impl FnOnce(&mut Parser<'_>),
    cache: &mut NodeCache,
) -> Parse {
    run(lexed, rules, root, grammar, cache).0
}

/// [`parse_with_cache`], and whether the grammar consumed every significant token.
pub(crate) fn run(
    lexed: &Lexed<'_>,
    rules: &impl SyntaxRules,
    root: SyntaxKind,
    grammar: impl FnOnce(&mut Parser<'_>),
    cache: &mut NodeCache,
) -> (Parse, bool) {
    assert_eq!(
        lexed.end_of_tokens(),
        TextSize::of(lexed.text()),
        "the tokens must cover the whole text"
    );
    let mut p = Parser::new(lexed, |kind| rules.is_trivia(kind), rules.brackets());
    let file = p.start();
    grammar(&mut p);
    let complete = p.at_end();
    if !complete {
        let rest = p.start();
        p.error("syntax.unexpected");
        while !p.at_end() {
            p.bump_any();
        }
        rest.complete(&mut p, SyntaxKind::ERROR);
    }
    file.complete(&mut p, root);
    let builder = GreenNodeBuilder::with_cache(cache);
    let (green, mut errors) = sink::build(lexed, rules, p.into_events(), builder);
    errors.extend(lexed.errors().iter().map(|&(index, code)| SyntaxError {
        code,
        offset: lexed.range(index).start(),
        expected: None,
    }));
    errors.sort_by(SyntaxError::order);
    (Parse { green, errors }, complete)
}

#[cfg(test)]
#[path = "parse_test.rs"]
mod tests;
