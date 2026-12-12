//! The outline of a Java file: its types and their members, for the file structure popup and
//! the breadcrumbs. A node's range runs from its name (where going to it lands) to the end of
//! its declaration, so the nodes that hold a position are the declarations it lies in.

use devforge_java_syntax::kinds::{
    ANNOTATION_TYPE_DECL, ARRAY_TYPE, CLASS_BODY, CLASS_DECL, CLASS_TYPE, COMPACT_CONSTRUCTOR_DECL,
    CONSTRUCTOR_DECL, DIM, DOT3, ENUM_BODY, ENUM_CONSTANT, ENUM_DECL, FIELD_DECL,
    INITIALIZER_BLOCK, INTERFACE_DECL, METHOD_DECL, MODULE_DECL, NAME, PARAM, PARAM_LIST,
    PRIMITIVE_TYPE, QUALIFIED_NAME, RECORD_COMPONENT, RECORD_DECL, RECORD_HEADER, STATIC_KW,
    TYPE_PARAMS, VARIABLE_DECLARATOR,
};
use devforge_syntax::{SyntaxKind, SyntaxNode};
use serde::Serialize;

use crate::{is_trivia, trimmed};

/// One declaration of the outline, offsets in bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OutlineNode {
    pub name: String,
    /// The signature or type, such as `(int, String): void` for a method.
    pub detail: Option<String>,
    /// `class`, `interface`, `enum`, `record`, `annotation`, `module`, `method`,
    /// `constructor`, `field`, `constant` or `initializer`.
    pub kind: &'static str,
    pub start: u32,
    pub end: u32,
    pub children: Vec<OutlineNode>,
}

/// The outline of the file under `root`, in the order of the text.
pub fn outline(root: &SyntaxNode) -> Vec<OutlineNode> {
    let mut nodes = Vec::new();
    members(root, &mut nodes);
    nodes
}

/// The declarations directly under `parent`, added to `out`.
fn members(parent: &SyntaxNode, out: &mut Vec<OutlineNode>) {
    for child in parent.children() {
        match child.kind() {
            FIELD_DECL => {
                let ty = type_of(&child);
                for declarator in child.children().filter(|n| n.kind() == VARIABLE_DECLARATOR) {
                    let detail = ty.as_ref().map(|ty| ty.clone() + &dims(&declarator));
                    out.extend(named(
                        &declarator,
                        "field",
                        detail,
                        child.text_range().end(),
                    ));
                }
            }
            _ => out.extend(declaration(&child)),
        }
    }
}

/// The outline node of the declaration `node`, if it is one (fields aside).
fn declaration(node: &SyntaxNode) -> Option<OutlineNode> {
    let kind = node.kind();
    let end = node.text_range().end();
    let mut outline = match kind {
        CLASS_DECL | INTERFACE_DECL | ENUM_DECL | RECORD_DECL | ANNOTATION_TYPE_DECL => {
            let detail = child(node, TYPE_PARAMS).map(|p| compact(&p));
            named(node, type_kind(kind), detail, end)?
        }
        METHOD_DECL => {
            let returns = type_of(node).unwrap_or_default();
            let detail = format!("{}: {returns}", params(node));
            named(node, "method", Some(detail), end)?
        }
        CONSTRUCTOR_DECL => named(node, "constructor", Some(params(node)), end)?,
        COMPACT_CONSTRUCTOR_DECL => named(node, "constructor", None, end)?,
        ENUM_CONSTANT => named(node, "constant", None, end)?,
        INITIALIZER_BLOCK => {
            let range = trimmed(node)?;
            let static_ = node.children_with_tokens().any(|e| e.kind() == STATIC_KW);
            OutlineNode {
                name: if static_ { "static {…}" } else { "{…}" }.to_string(),
                detail: None,
                kind: "initializer",
                start: range.start().raw(),
                end: range.end().raw(),
                children: Vec::new(),
            }
        }
        MODULE_DECL => {
            let name = child(node, QUALIFIED_NAME)?;
            let range = trimmed(&name)?;
            OutlineNode {
                name: compact(&name),
                detail: None,
                kind: "module",
                start: range.start().raw(),
                end: end.raw(),
                children: Vec::new(),
            }
        }
        _ => return None,
    };
    if let Some(header) = child(node, RECORD_HEADER) {
        for component in header.children().filter(|n| n.kind() == RECORD_COMPONENT) {
            let detail = type_of(&component).map(|ty| ty + &varargs(&component));
            let end = component.text_range().end();
            outline
                .children
                .extend(named(&component, "field", detail, end));
        }
    }
    for body in node
        .children()
        .filter(|n| matches!(n.kind(), CLASS_BODY | ENUM_BODY))
    {
        members(&body, &mut outline.children);
    }
    Some(outline)
}

fn type_kind(kind: SyntaxKind) -> &'static str {
    match kind {
        INTERFACE_DECL => "interface",
        ENUM_DECL => "enum",
        RECORD_DECL => "record",
        ANNOTATION_TYPE_DECL => "annotation",
        _ => "class",
    }
}

/// A node named by the `Name` child of `node`, from that name to `end`.
fn named(
    node: &SyntaxNode,
    kind: &'static str,
    detail: Option<String>,
    end: devforge_syntax::TextSize,
) -> Option<OutlineNode> {
    let name = child(node, NAME)?;
    let range = trimmed(&name)?;
    Some(OutlineNode {
        name: compact(&name),
        detail: detail.filter(|d| !d.is_empty()),
        kind,
        start: range.start().raw(),
        end: end.raw(),
        children: Vec::new(),
    })
}

fn child(node: &SyntaxNode, kind: SyntaxKind) -> Option<SyntaxNode> {
    node.children().find(|n| n.kind() == kind)
}

/// The text of the type directly under `node`.
fn type_of(node: &SyntaxNode) -> Option<String> {
    node.children()
        .find(|n| matches!(n.kind(), PRIMITIVE_TYPE | CLASS_TYPE | ARRAY_TYPE))
        .map(|ty| compact(&ty))
}

/// `[]` for each dimension written after the name of `node`.
fn dims(node: &SyntaxNode) -> String {
    "[]".repeat(node.children().filter(|n| n.kind() == DIM).count())
}

/// `...` when `node` (a parameter or component) takes any number of values.
fn varargs(node: &SyntaxNode) -> String {
    let dots = node.children_with_tokens().any(|e| e.kind() == DOT3);
    if dots { "...".into() } else { String::new() }
}

/// The types of the parameters of `node`, as `(int, String...)`.
fn params(node: &SyntaxNode) -> String {
    let types: Vec<String> = child(node, PARAM_LIST)
        .into_iter()
        .flat_map(|list| list.children().filter(|n| n.kind() == PARAM))
        .map(|param| type_of(&param).unwrap_or_default() + &varargs(&param) + &dims(&param))
        .collect();
    format!("({})", types.join(", "))
}

/// The text of `node` on one line: its tokens without comments, a space only between two words,
/// after a comma and between a wildcard and its bound.
fn compact(node: &SyntaxNode) -> String {
    let mut text = String::new();
    let mut last: Option<char> = None;
    for token in node
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| !is_trivia(t.kind()))
    {
        let token = token.text();
        let first = token.chars().next();
        let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '$');
        if (word(last) && word(first)) || last == Some(',') || (last == Some('?') && word(first)) {
            text.push(' ');
        }
        text.push_str(token);
        last = token.chars().last();
    }
    text
}

#[cfg(test)]
#[path = "outline_test.rs"]
mod tests;
