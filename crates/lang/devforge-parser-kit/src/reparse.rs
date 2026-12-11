//! Bringing a parse up to date after an edit without parsing the whole text again.

use devforge_syntax::{
    GreenToken, NodeCache, NodeOrToken, SyntaxKind, SyntaxNode, SyntaxToken, TextRange, TextSize,
};
use devforge_text::TextEdit;

use crate::lexed::Lexed;
use crate::parse::{self, Parse, SyntaxError, SyntaxRules};
use crate::parser::{Parser, all_paired};

/// A grammar entry point.
pub type Grammar = fn(&mut Parser<'_>);

/// A language as the parser kit runs it: its lexer, its grammar, and what it lets be parsed
/// again on its own.
pub trait Language: SyntaxRules {
    /// Cuts `text` into tokens. Must not depend on anything before the text: a token lexes
    /// the same wherever it stands.
    fn lex<'a>(&self, text: &'a str) -> Lexed<'a>;

    /// The kind of a whole file's root node.
    fn root(&self) -> SyntaxKind;

    /// The grammar of a whole file, run inside its root node.
    fn grammar(&self) -> Grammar;

    /// The grammar of one node of `kind` on its own, run inside that node, when such a node
    /// can be parsed again by itself: the grammar parses it the same wherever it is, and the
    /// node's parent takes it whole whatever is inside. A block between brackets, parsed with
    /// [`Parser::open`], is the usual one. By default none.
    fn reparser(&self, kind: SyntaxKind) -> Option<Grammar> {
        let _ = kind;
        None
    }

    /// True when a token of `kind` whose text changes from `old` to `new` (and still lexes as
    /// one token of `kind`) leaves the tree as it is. Not so for a word that is a keyword in
    /// some places, or for whitespace when blank lines decide where comments belong. By
    /// default never.
    fn relex_token(&self, kind: SyntaxKind, old: &str, new: &str) -> bool {
        let _ = (kind, old, new);
        false
    }
}

/// How [`reparse`] brought the parse up to date.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reparsed {
    /// Only the edited token was lexed again.
    Token,
    /// Only a node of this kind was parsed again.
    Node(SyntaxKind),
    /// The whole text was parsed again.
    Full,
}

/// Parses a whole text.
pub fn parse_text(language: &impl Language, text: &str) -> Parse {
    let lexed = language.lex(text);
    parse::parse(&lexed, language, language.root(), language.grammar())
}

/// The parse of the text `old` was made from, after `edit`: the same tree and errors
/// [`parse_text`] would give, made from as little of the text as it can.
///
/// # Panics
/// When the edit reaches past the text or cuts a character.
pub fn reparse(language: &impl Language, old: &Parse, edit: &TextEdit) -> (Parse, Reparsed) {
    assert!(
        edit.range.end() <= old.green.text_len(),
        "edit {:?} past the end of the text",
        edit.range
    );
    let root = old.syntax();
    if let Some(parse) = relex(language, old, &root, edit) {
        return (parse, Reparsed::Token);
    }
    if let Some((parse, kind)) = reparse_node(language, old, &root, edit) {
        return (parse, Reparsed::Node(kind));
    }
    let text = splice(&old.green.text(), TextSize::ZERO, edit);
    (parse_text(language, &text), Reparsed::Full)
}

/// `text`, which starts at `start` in the whole text, with `edit` made.
fn splice(text: &str, start: TextSize, edit: &TextEdit) -> String {
    let from = (edit.range.start() - start).to_usize();
    let to = (edit.range.end() - start).to_usize();
    let mut out = String::with_capacity(text.len() - (to - from) + edit.insert.len());
    out.push_str(&text[..from]);
    out.push_str(&edit.insert);
    out.push_str(&text[to..]);
    out
}

/// The edit within one token that lexes again as one token of the same kind.
fn relex(
    language: &impl Language,
    old: &Parse,
    root: &SyntaxNode,
    edit: &TextEdit,
) -> Option<Parse> {
    let NodeOrToken::Token(token) = root.covering_element(edit.range) else {
        return None;
    };
    let range = token.text_range();
    let text = splice(token.text(), range.start(), edit);
    if text.is_empty() || !language.relex_token(token.kind(), token.text(), &text) {
        return None;
    }
    let lexed = language.lex(&text);
    if lexed.len() != 1 || lexed.kind(0) != token.kind() || !lexed.errors().is_empty() {
        return None;
    }
    // A problem reported at the token may be about it, and may change with it.
    if old
        .errors
        .iter()
        .any(|error| range.start() <= error.offset && error.offset < range.end())
    {
        return None;
    }
    let apart_from = |neighbour: Option<SyntaxToken>, before: bool| {
        neighbour.is_none_or(|neighbour| {
            if before {
                lex_apart(language, neighbour.text(), &text)
            } else {
                lex_apart(language, &text, neighbour.text())
            }
        })
    };
    if !apart_from(token.prev_token(), true) || !apart_from(token.next_token(), false) {
        return None;
    }
    let green = token.replace_with(GreenToken::new(token.kind(), &text));
    let errors = moved(
        &old.errors,
        range,
        TextSize::of(&text),
        Vec::new(),
        |offset| range.start() < offset && offset < range.end(),
    );
    Some(Parse { green, errors })
}

/// True when `left` and `right` written together lex as they do apart.
fn lex_apart(language: &impl Language, left: &str, right: &str) -> bool {
    let tokens = |lexed: &Lexed<'_>| {
        (0..lexed.len())
            .map(|index| (lexed.kind(index), lexed.range(index).len()))
            .collect::<Vec<_>>()
    };
    let joined = format!("{left}{right}");
    let mut apart = tokens(&language.lex(left));
    apart.extend(tokens(&language.lex(right)));
    tokens(&language.lex(&joined)) == apart
}

/// The smallest node around the edit that the language can parse on its own, parsed again.
fn reparse_node(
    language: &impl Language,
    old: &Parse,
    root: &SyntaxNode,
    edit: &TextEdit,
) -> Option<(Parse, SyntaxKind)> {
    let around = match root.covering_element(edit.range) {
        NodeOrToken::Node(node) => node,
        NodeOrToken::Token(token) => token.parent(),
    };
    let (node, grammar) = around.ancestors().find_map(|node| {
        let grammar = language.reparser(node.kind())?;
        edit_is_inside(language, &node, edit.range).then_some((node, grammar))
    })?;
    let range = node.text_range();
    let old_text = node.text();
    let text = splice(&old_text, range.start(), edit);
    // Brackets all paired, before and after: the node pairs nothing outside it, so the rest
    // of the tree stays as it was.
    if !all_paired(&language.lex(&old_text), language) {
        return None;
    }
    let lexed = language.lex(&text);
    if !all_paired(&lexed, language) {
        return None;
    }
    let (parse, complete) = parse::run(
        &lexed,
        language,
        node.kind(),
        grammar,
        &mut NodeCache::new(),
    );
    let len = TextSize::of(&text);
    // A problem at the node's very start or end may belong to its parent: leave it to a full
    // parse.
    if !complete
        || parse
            .errors
            .iter()
            .any(|error| error.offset == TextSize::ZERO || error.offset == len)
    {
        return None;
    }
    let inner = parse
        .errors
        .into_iter()
        .map(|error| SyntaxError {
            offset: error.offset + range.start(),
            ..error
        })
        .collect();
    let errors = moved(&old.errors, range, len, inner, |offset| {
        range.start() < offset && offset < range.end()
    });
    Some((
        Parse {
            green: node.replace_with(parse.green),
            errors,
        },
        node.kind(),
    ))
}

/// True when `edit` lies between the node's first and last significant tokens, leaving both
/// as they are.
fn edit_is_inside(language: &impl Language, node: &SyntaxNode, edit: TextRange) -> bool {
    let mut significant = node
        .descendants_with_tokens()
        .filter_map(NodeOrToken::into_token)
        .filter(|token| !language.is_trivia(token.kind()));
    let Some(first) = significant.next() else {
        return false;
    };
    let Some(last) = significant.last() else {
        return false;
    };
    first.text_range().end() <= edit.start() && edit.end() <= last.text_range().start()
}

/// `errors` after the text in `range` became `len` bytes long: those `dropped` go, `added`
/// come in, and those after the range move with its end.
fn moved(
    errors: &[SyntaxError],
    range: TextRange,
    len: TextSize,
    added: Vec<SyntaxError>,
    dropped: impl Fn(TextSize) -> bool,
) -> Vec<SyntaxError> {
    let mut out: Vec<SyntaxError> = errors
        .iter()
        .filter(|error| !dropped(error.offset))
        .map(|error| {
            let mut error = error.clone();
            if error.offset >= range.end() {
                error.offset = error.offset - range.end() + range.start() + len;
            }
            error
        })
        .chain(added)
        .collect();
    out.sort_by(SyntaxError::order);
    out
}

#[cfg(test)]
#[path = "reparse_test.rs"]
mod tests;
