//! The flow errors of a file's bodies (see `devforge_java_flow`): statements that cannot be
//! reached, methods that do not return a value on every path, and local variables read
//! before they are assigned. A body the parser found wrong gets none.

use std::collections::{BTreeMap, HashSet};

use devforge_java_flow::Problem;
use devforge_java_hir::Body;
use devforge_java_syntax::kinds::{
    BLOCK, CLASS_DECL, COMPACT_CONSTRUCTOR_DECL, CONSTRUCTOR_DECL, ENUM_DECL, FIELD_DECL, FINAL_KW,
    INITIALIZER_BLOCK, INTERFACE_DECL, METHOD_DECL, MODIFIERS, NAME, PRIMITIVE_TYPE, R_CURLY,
    RECORD_DECL, VARIABLE_DECLARATOR, VOID_KW,
};
use devforge_syntax::{SyntaxNode, TextRange};

use super::SourceFile;
use crate::Diagnostic;

impl SourceFile {
    /// The flow errors of the file's bodies, in no particular order.
    pub(crate) fn flow_diagnostics(&self) -> Vec<Diagnostic> {
        let constants = final_fields(&self.root);
        let maybe_constant = |name: &str| looks_constant(name) || constants.contains(name);
        let mut found = Vec::new();
        for owner in self.root.descendants().filter(is_body_owner) {
            let range = owner.text_range();
            if self
                .errors
                .iter()
                .any(|&offset| range.start() <= offset && offset <= range.end())
            {
                continue;
            }
            let returns_value = owner.kind() == METHOD_DECL && !returns_void(&owner);
            let (body, map) = Body::lower(&owner);
            for problem in devforge_java_flow::check(&body, returns_value, &maybe_constant) {
                let (range, key, name) = match problem {
                    Problem::Unreachable(stmt) => {
                        let Some((_, range)) = map.stmt_syntax(stmt) else {
                            continue;
                        };
                        (self.trim(range), "java.flow.unreachable", None)
                    }
                    Problem::MissingReturn => {
                        // The closing brace of the method's block.
                        let Some(brace) = owner
                            .children()
                            .find(|c| c.kind() == BLOCK)
                            .and_then(|block| block.last_token())
                            .filter(|token| token.kind() == R_CURLY)
                        else {
                            continue;
                        };
                        (Some(brace.text_range()), "java.flow.missing-return", None)
                    }
                    Problem::Unassigned { expr, name } => {
                        let Some((_, range)) = map.expr_syntax(expr) else {
                            continue;
                        };
                        (self.trim(range), "java.flow.unassigned", Some(name))
                    }
                };
                let Some(range) = range else {
                    continue;
                };
                let mut params = BTreeMap::new();
                if let Some(name) = name {
                    params.insert("name", name);
                }
                found.push(Diagnostic {
                    start: range.start().raw(),
                    end: range.end().raw(),
                    severity: "error",
                    key,
                    params,
                });
            }
        }
        found
    }

    /// `range` without the whitespace and comments at its ends.
    fn trim(&self, range: TextRange) -> Option<TextRange> {
        match self.root.covering_element(range) {
            devforge_syntax::NodeOrToken::Node(node) => crate::trimmed(&node),
            devforge_syntax::NodeOrToken::Token(token) => Some(token.text_range()),
        }
    }
}

/// Whether `node` has a body of its own: a method, constructor, initializer or field.
fn is_body_owner(node: &SyntaxNode) -> bool {
    match node.kind() {
        METHOD_DECL | CONSTRUCTOR_DECL | COMPACT_CONSTRUCTOR_DECL | INITIALIZER_BLOCK => true,
        VARIABLE_DECLARATOR => node.parent().is_some_and(|p| p.kind() == FIELD_DECL),
        _ => false,
    }
}

fn returns_void(method: &SyntaxNode) -> bool {
    method.children().any(|child| {
        child.kind() == PRIMITIVE_TYPE && child.children_with_tokens().any(|t| t.kind() == VOID_KW)
    })
}

/// A name written the way constants are (`DEBUG`, `MAX_SIZE`).
fn looks_constant(name: &str) -> bool {
    name.chars().any(|c| c.is_ascii_uppercase())
        && name
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

/// The names of the fields the file declares that may be constant variables: `final` ones,
/// and every field of an interface.
fn final_fields(root: &SyntaxNode) -> HashSet<String> {
    let mut names = HashSet::new();
    for field in root.descendants().filter(|n| n.kind() == FIELD_DECL) {
        let in_interface = field
            .ancestors()
            .skip(1)
            .find(|n| {
                matches!(
                    n.kind(),
                    CLASS_DECL | INTERFACE_DECL | ENUM_DECL | RECORD_DECL
                ) || n.kind() == devforge_java_syntax::kinds::ANNOTATION_TYPE_DECL
            })
            .is_some_and(|owner| {
                matches!(
                    owner.kind(),
                    INTERFACE_DECL | devforge_java_syntax::kinds::ANNOTATION_TYPE_DECL
                )
            });
        let is_final = field
            .children()
            .filter(|c| c.kind() == MODIFIERS)
            .any(|m| m.children_with_tokens().any(|t| t.kind() == FINAL_KW));
        if !(is_final || in_interface) {
            continue;
        }
        for declarator in field.children().filter(|c| c.kind() == VARIABLE_DECLARATOR) {
            if let Some(name) = declarator.children().find(|c| c.kind() == NAME) {
                names.insert(name.text().to_string().trim().to_string());
            }
        }
    }
    names
}
