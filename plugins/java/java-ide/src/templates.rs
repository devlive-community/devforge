//! Where a live template's abbreviation stands in a Java file, as the contexts the plugin's
//! templates name: `statement` where a statement may start, `declaration` where a class
//! member may, `expression` elsewhere in code, and `other` outside any class. Nothing in a
//! comment or a string.
//!
//! While an abbreviation is typed the file around it seldom parses as meant (`sout` above a
//! call reads as a method declaration), so the context is read from the file without it.

use devforge_java_syntax::kinds::{
    ARROW, BLOCK, BLOCK_COMMENT, CHAR_LITERAL, CLASS_BODY, COLON, DO_KW, DOC_COMMENT, ELSE_KW,
    ENUM_BODY, FOR_EACH_STMT, FOR_STMT, IF_STMT, L_CURLY, LABELED_STMT, LINE_COMMENT, R_CURLY,
    R_PAREN, SEMICOLON, SOURCE_FILE, STRING_LITERAL, SWITCH_GROUP, SWITCH_LABEL, SWITCH_RULE,
    TEXT_BLOCK, VARIABLE_DECLARATOR, WHILE_STMT,
};
use devforge_syntax::{NodeOrToken, SyntaxNode, SyntaxToken, TextRange, TextSize};

use crate::navigate::extract::{extractable, is_expression, is_statement};
use crate::{is_trivia, trimmed};

pub const STATEMENT: &str = "statement";
pub const DECLARATION: &str = "declaration";
pub const EXPRESSION: &str = "expression";
pub const OTHER: &str = "other";

/// The contexts at byte `offset` of `text`, where an abbreviation starts: one of the four, or
/// none in a comment or a string.
pub fn template_contexts(text: &str, offset: usize) -> Vec<&'static str> {
    let Some(offset) = text.is_char_boundary(offset).then_some(offset) else {
        return Vec::new();
    };
    let end = offset
        + text[offset..]
            .char_indices()
            .find(|(_, c)| !(c.is_alphanumeric() || *c == '_'))
            .map_or(text.len() - offset, |(at, _)| at);
    let Ok(at) = u32::try_from(offset).map(TextSize::from) else {
        return Vec::new();
    };
    let root = devforge_java_parser::parse(text).syntax();
    if let Some(token) = root.token_at_offset(at).right_biased()
        && matches!(
            token.kind(),
            LINE_COMMENT | BLOCK_COMMENT | DOC_COMMENT | STRING_LITERAL | CHAR_LITERAL | TEXT_BLOCK
        )
        && token.text_range().start() < at
    {
        return Vec::new();
    }
    let without = format!("{}{}", &text[..offset], &text[end..]);
    let root = devforge_java_parser::parse(&without).syntax();
    let before = root
        .token_at_offset(at)
        .left_biased()
        .filter(|t| t.text_range().end() <= at)
        .or_else(|| {
            root.token_at_offset(at)
                .right_biased()
                .and_then(|t| t.prev_token())
        });
    let before = before.and_then(|t| {
        std::iter::successors(Some(t), SyntaxToken::prev_token).find(|t| !is_trivia(t.kind()))
    });
    vec![context_after(before)]
}

/// What the code at bytes `start..end` of `text` is, for a template that surrounds it:
/// `statement` for whole statements next to each other, `expression` for a whole expression
/// with a value of its own, and nothing for anything else, such as half a statement.
pub fn surround_contexts(text: &str, start: usize, end: usize) -> Vec<&'static str> {
    if start >= end || !text.is_char_boundary(start) || !text.is_char_boundary(end) {
        return Vec::new();
    }
    let (Ok(from), Ok(to)) = (u32::try_from(start), u32::try_from(end)) else {
        return Vec::new();
    };
    let chosen = TextRange::new(TextSize::from(from), TextSize::from(to));
    let root = devforge_java_parser::parse(text).syntax();
    if !root.text_range().contains_range(chosen) {
        return Vec::new();
    }
    // The code without the comments at its ends; a comment cut in two is not whole.
    let inside = root
        .descendants_with_tokens()
        .filter_map(NodeOrToken::into_token)
        .filter(|t| {
            t.text_range()
                .intersect(chosen)
                .is_some_and(|r| !r.is_empty())
        });
    let mut code: Option<TextRange> = None;
    for token in inside {
        if !chosen.contains_range(token.text_range()) {
            return Vec::new();
        }
        if !is_trivia(token.kind()) {
            code = Some(code.map_or(token.text_range(), |c| c.cover(token.text_range())));
        }
    }
    let Some(code) = code else {
        return Vec::new();
    };
    let covering = match root.covering_element(code) {
        NodeOrToken::Node(node) => node,
        NodeOrToken::Token(token) => token.parent(),
    };
    let same = |node: &SyntaxNode| trimmed(node) == Some(code);
    let one = covering
        .ancestors()
        .take_while(|n| same(n))
        .filter(is_statement)
        .last();
    if let Some(statement) = one {
        // What follows the arrow of a `case` is no place for just any statement.
        let after_arrow = statement.parent().is_some_and(|p| p.kind() == SWITCH_RULE);
        return if after_arrow {
            Vec::new()
        } else {
            vec![STATEMENT]
        };
    }
    if matches!(covering.kind(), BLOCK | SWITCH_GROUP) {
        let within: Vec<SyntaxNode> = covering
            .children()
            .filter(|n| {
                trimmed(n).is_some_and(|r| r.intersect(code).is_some_and(|i| !i.is_empty()))
            })
            .collect();
        let bounds = |n: Option<&SyntaxNode>| n.and_then(trimmed);
        let whole = bounds(within.first()).is_some_and(|r| r.start() == code.start())
            && bounds(within.last()).is_some_and(|r| r.end() == code.end())
            && within.iter().all(|n| n.kind() != SWITCH_LABEL);
        if whole {
            return vec![STATEMENT];
        }
    }
    let expression = covering
        .ancestors()
        .take_while(|n| same(n))
        .filter(is_expression)
        .last();
    match expression {
        Some(node) if extractable(&node) => vec![EXPRESSION],
        _ => Vec::new(),
    }
}

/// The context right after the token `before` (the last before the abbreviation).
fn context_after(before: Option<SyntaxToken>) -> &'static str {
    let Some(token) = before else {
        return OTHER;
    };
    let parent = token.parent();
    match token.kind() {
        // An `if (…)`, a loop's head: its body is a statement.
        R_PAREN
            if matches!(
                parent.kind(),
                IF_STMT | WHILE_STMT | FOR_STMT | FOR_EACH_STMT
            ) =>
        {
            return STATEMENT;
        }
        ELSE_KW | DO_KW => return STATEMENT,
        ARROW if parent.kind() == SWITCH_RULE => return STATEMENT,
        COLON if matches!(parent.kind(), SWITCH_LABEL | SWITCH_GROUP | LABELED_STMT) => {
            return STATEMENT;
        }
        // Between the parts of a `for` head.
        SEMICOLON if parent.kind() == FOR_STMT => return EXPRESSION,
        // After an enum's constants.
        SEMICOLON if parent.kind() == ENUM_BODY => return DECLARATION,
        L_CURLY => {
            return match parent.kind() {
                BLOCK => STATEMENT,
                CLASS_BODY | ENUM_BODY => DECLARATION,
                _ => in_code(&parent),
            };
        }
        SEMICOLON | R_CURLY => return where_is(&parent),
        _ => {}
    }
    in_code(&parent)
}

/// After the end of `node` (a statement, a member, a block): what may come next where it is.
fn where_is(node: &SyntaxNode) -> &'static str {
    for node in node.ancestors() {
        let Some(parent) = node.parent() else {
            return OTHER;
        };
        match parent.kind() {
            BLOCK | SWITCH_GROUP | SWITCH_RULE => return STATEMENT,
            CLASS_BODY | ENUM_BODY => return DECLARATION,
            SOURCE_FILE => return OTHER,
            _ => {}
        }
    }
    OTHER
}

/// Inside `node` but not where a statement or member starts: an expression when in a body or
/// an initializer, else what comes after `node`.
fn in_code(node: &SyntaxNode) -> &'static str {
    if node
        .ancestors()
        .any(|a| matches!(a.kind(), BLOCK | VARIABLE_DECLARATOR))
    {
        EXPRESSION
    } else {
        where_is(node)
    }
}

#[cfg(test)]
#[path = "templates_test.rs"]
mod tests;
