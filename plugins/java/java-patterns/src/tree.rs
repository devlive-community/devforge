//! Views of a syntax tree without its white space and comments.

use devforge_java_syntax::kinds::*;
use devforge_java_syntax::{SyntaxKind, SyntaxNode, SyntaxToken};
use devforge_syntax::NodeOrToken;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Clone)]
pub enum Element {
    Node(SyntaxNode),
    Token(SyntaxToken),
}

pub fn is_trivia(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        WHITESPACE | LINE_COMMENT | BLOCK_COMMENT | DOC_COMMENT
    )
}

pub fn tokens(node: &SyntaxNode) -> impl Iterator<Item = SyntaxToken> + use<> {
    node.descendants_with_tokens()
        .filter_map(NodeOrToken::into_token)
        .filter(|token| !is_trivia(token.kind()))
}

/// The children of `node` that hold code.
pub fn elements(node: &SyntaxNode) -> Vec<Element> {
    node.children_with_tokens()
        .filter_map(|element| match element {
            NodeOrToken::Node(node) => tokens(&node).next().map(|_| Element::Node(node)),
            NodeOrToken::Token(token) => {
                (!is_trivia(token.kind())).then_some(Element::Token(token))
            }
        })
        .collect()
}

pub fn element_tokens(element: &Element) -> Vec<SyntaxToken> {
    match element {
        Element::Node(node) => tokens(node).collect(),
        Element::Token(token) => vec![token.clone()],
    }
}

fn token_span(token: &SyntaxToken) -> Span {
    let range = token.text_range();
    Span {
        start: range.start().into(),
        end: range.end().into(),
    }
}

/// Where the code of `node` is: comments that belong to it come before.
pub fn span(node: &SyntaxNode) -> Span {
    let mut all = tokens(node);
    let Some(first) = all.next() else {
        let start = node.text_range().start().into();
        return Span { start, end: start };
    };
    let last = all.last().unwrap_or_else(|| first.clone());
    Span {
        start: token_span(&first).start,
        end: token_span(&last).end,
    }
}

pub fn element_span(element: &Element) -> Span {
    match element {
        Element::Node(node) => span(node),
        Element::Token(token) => token_span(token),
    }
}

pub fn is_type(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        PRIMITIVE_TYPE | CLASS_TYPE | ARRAY_TYPE | WILDCARD_TYPE
    )
}

pub fn is_expression(kind: SyntaxKind) -> bool {
    is_compound(kind)
        || matches!(
            kind,
            LITERAL
                | NAME_EXPR
                | THIS_EXPR
                | SUPER_EXPR
                | PAREN_EXPR
                | FIELD_ACCESS
                | METHOD_CALL
                | NEW_EXPR
                | ARRAY_CREATION
                | ARRAY_ACCESS
                | METHOD_REF
                | CLASS_LITERAL
        )
}

/// Whether an expression of `kind` needs parentheses as a part of another.
pub fn is_compound(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        LAMBDA_EXPR
            | CAST_EXPR
            | PREFIX_EXPR
            | POSTFIX_EXPR
            | BINARY_EXPR
            | INSTANCEOF_EXPR
            | CONDITIONAL_EXPR
            | ASSIGN_EXPR
            | SWITCH_EXPR
    )
}

/// Whether what is in an expression of `kind` may need parentheses.
pub fn takes_operands(kind: SyntaxKind) -> bool {
    is_compound(kind) && !matches!(kind, LAMBDA_EXPR | ASSIGN_EXPR | SWITCH_EXPR)
        || matches!(kind, FIELD_ACCESS | METHOD_CALL | ARRAY_ACCESS | METHOD_REF)
}

pub fn is_statement(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        BLOCK
            | LOCAL_VAR_DECL
            | EXPR_STMT
            | IF_STMT
            | WHILE_STMT
            | DO_STMT
            | FOR_STMT
            | FOR_EACH_STMT
            | RETURN_STMT
            | BREAK_STMT
            | CONTINUE_STMT
            | THROW_STMT
            | YIELD_STMT
            | ASSERT_STMT
            | TRY_STMT
            | SWITCH_STMT
            | SYNCHRONIZED_STMT
            | LABELED_STMT
            | EMPTY_STMT
    )
}
