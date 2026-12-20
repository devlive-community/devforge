//! Declarations nothing uses: local variables never read or written, and private fields and
//! methods whose name the file never writes again. Warnings, as javac's `-Xlint` does not give
//! them but a reader wants to know.
//!
//! A name is taken as used whenever it may be: a private member whose name appears anywhere
//! else in the file, a member of a class carrying annotations (Lombok writes accessors of its
//! fields), a member with annotations of its own (frameworks call them), the members
//! serialization calls by name. `@SuppressWarnings("unused")` (or `"all"`) on it or on what
//! declares it keeps it quiet.

use std::collections::{BTreeMap, HashSet};

use devforge_java_hir::{Body, Expr, Stmt};
use devforge_java_resolve::{BodyNames, NameRef, binding_name, is_body_owner};
use devforge_java_syntax::kinds::{
    ANNOTATION, ANNOTATION_TYPE_DECL, CLASS_BODY, CLASS_DECL, ENUM_DECL, FIELD_DECL, FOR_STMT,
    IDENT, INTERFACE_DECL, LOCAL_VAR_DECL, METHOD_DECL, MODIFIERS, NAME, PRIVATE_KW, RECORD_DECL,
    STRING_LITERAL, VARIABLE_DECLARATOR,
};
use devforge_syntax::{NodeOrToken, SyntaxNode, SyntaxToken, TextRange};

use super::SourceFile;
use crate::Diagnostic;

pub(super) const VARIABLE: &str = "java.unused.variable";
pub(super) const FIELD: &str = "java.unused.field";
pub(super) const METHOD: &str = "java.unused.method";

/// What serialization reads or calls by name, used or not.
const SERIAL: [&str; 7] = [
    "serialVersionUID",
    "serialPersistentFields",
    "writeObject",
    "readObject",
    "readObjectNoData",
    "writeReplace",
    "readResolve",
];

/// The warnings for the declarations of `file` nothing uses, in the order of the text.
pub(super) fn unused_declarations(file: &SourceFile) -> Vec<Diagnostic> {
    let root = &file.root;
    let mut found = Vec::new();
    // Every identifier of the file by its text, with where it is.
    let mut idents: BTreeMap<String, Vec<TextRange>> = BTreeMap::new();
    for element in root.descendants_with_tokens() {
        if let NodeOrToken::Token(token) = element
            && token.kind() == IDENT
        {
            idents
                .entry(token.text().to_string())
                .or_default()
                .push(token.text_range());
        }
    }
    let elsewhere = |name: &SyntaxToken| {
        idents
            .get(name.text())
            .is_some_and(|all| all.iter().any(|r| *r != name.text_range()))
    };
    for node in root.descendants() {
        if is_body_owner(&node) {
            unused_locals(root, &node, &mut found);
        }
        let kind = match node.kind() {
            FIELD_DECL => FIELD,
            METHOD_DECL => METHOD,
            _ => continue,
        };
        if !is_private(&node) || annotated(&node) || in_annotated_type(&node) {
            continue;
        }
        let names: Vec<SyntaxToken> = if kind == FIELD {
            node.children()
                .filter(|c| c.kind() == VARIABLE_DECLARATOR)
                .filter_map(|d| name_of(&d))
                .collect()
        } else {
            name_of(&node).into_iter().collect()
        };
        for name in names {
            if SERIAL.contains(&name.text()) || elsewhere(&name) || suppressed(&node) {
                continue;
            }
            found.push(warning(&name, kind));
        }
    }
    found.sort_by(|a, b| (a.start, a.end, a.key).cmp(&(b.start, b.end, b.key)));
    found
}

/// The local variables of the body of `owner` nothing names again.
fn unused_locals(root: &SyntaxNode, owner: &SyntaxNode, found: &mut Vec<Diagnostic>) {
    let (body, map) = Body::lower(owner);
    let names = BodyNames::resolve(&body);
    let used: HashSet<_> = body
        .exprs()
        .filter(|(_, expr)| matches!(expr, Expr::Name(_)))
        .filter_map(|(id, _)| match names.name(id) {
            Some(NameRef::Local(pat)) => Some(pat),
            _ => None,
        })
        .collect();
    // Classes in the body are not lowered with it: a name they write may be a local.
    let classes: Vec<SyntaxNode> = owner
        .descendants()
        .skip(1)
        .filter(|n| n.kind() == CLASS_BODY)
        .collect();
    for (_, stmt) in body.stmts() {
        let Stmt::Local(declared) = stmt else {
            continue;
        };
        for (pat, _) in declared {
            if used.contains(pat) {
                continue;
            }
            let Some((kind, range)) = map.pat_syntax(*pat) else {
                continue;
            };
            let Some(name) = binding_name(root, kind, range).and_then(|r| ident_in(root, r)) else {
                continue;
            };
            let Some(declarator) = name
                .parent()
                .parent()
                .filter(|d| d.kind() == VARIABLE_DECLARATOR)
            else {
                continue;
            };
            let Some(declaration) = declarator.parent().filter(|d| d.kind() == LOCAL_VAR_DECL)
            else {
                continue;
            };
            // `for (int i = 0; ;)` and resources are left alone; `_` is meant to be unused.
            let in_header = declaration.parent().is_none_or(|p| p.kind() == FOR_STMT);
            let captured = classes.iter().any(|class| {
                class
                    .descendants_with_tokens()
                    .filter_map(NodeOrToken::into_token)
                    .any(|t| t.kind() == IDENT && t.text() == name.text())
            });
            if in_header || captured || name.text() == "_" || suppressed(&declaration) {
                continue;
            }
            found.push(warning(&name, VARIABLE));
        }
    }
}

fn warning(name: &SyntaxToken, key: &'static str) -> Diagnostic {
    let mut params = BTreeMap::new();
    params.insert("name", name.text().to_string());
    Diagnostic {
        start: name.text_range().start().raw(),
        end: name.text_range().end().raw(),
        severity: "warning",
        key,
        params,
    }
}

fn ident_in(root: &SyntaxNode, range: TextRange) -> Option<SyntaxToken> {
    match root.covering_element(range) {
        NodeOrToken::Token(token) if token.kind() == IDENT => Some(token),
        _ => None,
    }
}

/// The identifier of the `NAME` child of `node`.
fn name_of(node: &SyntaxNode) -> Option<SyntaxToken> {
    node.children()
        .find(|c| c.kind() == NAME)?
        .children_with_tokens()
        .filter_map(NodeOrToken::into_token)
        .find(|t| t.kind() == IDENT)
}

fn modifiers(node: &SyntaxNode) -> Option<SyntaxNode> {
    node.children().find(|c| c.kind() == MODIFIERS)
}

fn is_private(node: &SyntaxNode) -> bool {
    modifiers(node).is_some_and(|m| m.children_with_tokens().any(|e| e.kind() == PRIVATE_KW))
}

/// The annotations written on `node`.
fn annotations(node: &SyntaxNode) -> Vec<SyntaxNode> {
    modifiers(node)
        .map(|m| m.children().filter(|c| c.kind() == ANNOTATION).collect())
        .unwrap_or_default()
}

/// Whether `node` carries an annotation other than `@SuppressWarnings`.
fn annotated(node: &SyntaxNode) -> bool {
    annotations(node).iter().any(|a| !is_suppress_warnings(a))
}

fn in_annotated_type(node: &SyntaxNode) -> bool {
    node.ancestors().skip(1).any(|n| {
        matches!(
            n.kind(),
            CLASS_DECL | INTERFACE_DECL | ENUM_DECL | RECORD_DECL | ANNOTATION_TYPE_DECL
        ) && annotated(&n)
    })
}

/// The `@SuppressWarnings` annotation of `node`.
pub(super) fn suppress_warnings(node: &SyntaxNode) -> Option<SyntaxNode> {
    annotations(node).into_iter().find(is_suppress_warnings)
}

fn is_suppress_warnings(annotation: &SyntaxNode) -> bool {
    let text = annotation.text().to_string();
    let name: String = text
        .trim_start_matches('@')
        .split('(')
        .next()
        .unwrap_or_default()
        .split_whitespace()
        .collect();
    name == "SuppressWarnings" || name == "java.lang.SuppressWarnings"
}

/// Whether `@SuppressWarnings("unused")` or `("all")` is on `node` or on what declares it.
fn suppressed(node: &SyntaxNode) -> bool {
    node.ancestors().any(|n| {
        suppress_warnings(&n).is_some_and(|annotation| {
            annotation
                .descendants_with_tokens()
                .filter_map(NodeOrToken::into_token)
                .filter(|t| t.kind() == STRING_LITERAL)
                .any(|t| matches!(t.text().trim_matches('"'), "unused" | "all"))
        })
    })
}

#[cfg(test)]
#[path = "unused_test.rs"]
mod tests;
