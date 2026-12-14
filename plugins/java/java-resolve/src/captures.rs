//! Where names declared outside a body are found in the syntax tree: the local variables a
//! local or anonymous class captures from the bodies around it, and the helpers that find the
//! nodes a body's source map names.

use std::collections::HashMap;

use devforge_java_hir::{Body, BodySourceMap};
use devforge_java_stubs::{TypeRef, type_ref};
use devforge_java_syntax::kinds::{
    ANNOTATION_TYPE_DECL, CLASS_BODY, CLASS_DECL, COMPACT_CONSTRUCTOR_DECL, CONSTRUCTOR_DECL,
    ENUM_BODY, ENUM_CONSTANT, ENUM_DECL, EXTENDS_CLAUSE, FIELD_DECL, IDENT, IMPLEMENTS_CLAUSE,
    INITIALIZER_BLOCK, INTERFACE_DECL, METHOD_DECL, NAME, NEW_EXPR, RECORD_DECL, RECORD_HEADER,
    SOURCE_FILE, VARIABLE_DECLARATOR,
};
use devforge_java_syntax::nodes;
use devforge_syntax::{AstNode, NodeOrToken, SyntaxKind, SyntaxNode, TextRange};

use crate::locals::{BodyNames, ClassAt};

/// A body lowered, with its names.
struct Lowered {
    map: BodySourceMap,
    names: BodyNames,
}

/// The bodies around local and anonymous classes, lowered once for all the names asked.
#[derive(Default)]
pub struct Captures {
    lowered: HashMap<(SyntaxKind, TextRange), Lowered>,
}

impl std::fmt::Debug for Captures {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Captures")
            .field("bodies", &self.lowered.len())
            .finish()
    }
}

impl Captures {
    pub fn new() -> Self {
        Self::default()
    }

    /// The name of the local variable that `name`, used in the body of `owner` and declared
    /// in none of its scopes, stands for when it is captured: one of a body around a local or
    /// anonymous class that `owner` is in, which no field of a class in between hides: one it
    /// declares, or one it inherits (`inherits(class, name)`).
    pub fn declaration(
        &mut self,
        root: &SyntaxNode,
        owner: &SyntaxNode,
        name: &str,
        inherits: &dyn Fn(&SyntaxNode, &str) -> bool,
    ) -> Option<TextRange> {
        let mut at = owner.parent();
        while let Some(node) = at {
            let class = class_body(&node);
            if class.as_ref().is_some_and(|members| {
                declares_field(&node, members, name) || inherits(&node, name)
            }) {
                return None;
            }
            let local = class.is_some()
                && (node.kind() == NEW_EXPR
                    || node.parent().is_some_and(|p| {
                        !matches!(p.kind(), CLASS_BODY | ENUM_BODY | SOURCE_FILE)
                    }));
            if !local {
                at = node.parent();
                continue;
            }
            if matches!(
                node.kind(),
                RECORD_DECL | ENUM_DECL | INTERFACE_DECL | ANNOTATION_TYPE_DECL
            ) {
                // Static: they capture nothing.
                return None;
            }
            let outer = node.ancestors().skip(1).find(is_body_owner)?;
            let entry = self
                .lowered
                .entry((outer.kind(), outer.text_range()))
                .or_insert_with(|| {
                    let (body, map) = Body::lower(&outer);
                    Lowered {
                        names: BodyNames::resolve(&body),
                        map,
                    }
                });
            let class_at = if node.kind() == NEW_EXPR {
                entry.map.expr_of(&node).map(ClassAt::Anonymous)
            } else {
                entry.map.stmt_of(&node).map(ClassAt::Local)
            };
            if let Some(pat) = class_at.and_then(|at| entry.names.class_scope(at, name)) {
                let (kind, range) = entry.map.pat_syntax(pat)?;
                return binding_name(root, kind, range);
            }
            at = outer.parent();
        }
        None
    }
}

/// The member list of a class declaration or an anonymous class's `new`, if `node` is one.
pub fn class_body(node: &SyntaxNode) -> Option<SyntaxNode> {
    if !matches!(
        node.kind(),
        CLASS_DECL | INTERFACE_DECL | ENUM_DECL | RECORD_DECL | ANNOTATION_TYPE_DECL | NEW_EXPR
    ) {
        return None;
    }
    node.children()
        .find(|child| matches!(child.kind(), CLASS_BODY | ENUM_BODY))
}

/// The supertypes a class declaration or an anonymous class's `new` names, as written.
pub fn supertypes(class: &SyntaxNode) -> Vec<TypeRef> {
    let direct = |node: &SyntaxNode| {
        node.children()
            .filter_map(nodes::Type::cast)
            .map(|ty| type_ref(Some(ty)))
            .collect::<Vec<_>>()
    };
    if class.kind() == NEW_EXPR {
        return direct(class);
    }
    class
        .children()
        .filter(|child| matches!(child.kind(), EXTENDS_CLAUSE | IMPLEMENTS_CLAUSE))
        .flat_map(|clause| direct(&clause))
        .collect()
}

/// Whether the class `class` with the members `body` declares a field `name`: one of its
/// fields, enum constants or record components.
fn declares_field(class: &SyntaxNode, body: &SyntaxNode, name: &str) -> bool {
    let named = |node: &SyntaxNode| {
        node.children()
            .find(|child| child.kind() == NAME)
            .is_some_and(|n| n.text().trim() == name)
    };
    let fields = body
        .children()
        .filter(|member| member.kind() == FIELD_DECL)
        .flat_map(|field| field.children())
        .filter(|node| node.kind() == VARIABLE_DECLARATOR);
    let constants = body
        .children()
        .filter(|member| member.kind() == ENUM_CONSTANT);
    let components = class
        .children()
        .filter(|child| child.kind() == RECORD_HEADER)
        .flat_map(|header| header.children());
    fields
        .chain(constants)
        .chain(components)
        .any(|node| named(&node))
}

/// Whether `node` has a body of its own: a method, constructor, initializer, field
/// initializer or enum constant.
pub fn is_body_owner(node: &SyntaxNode) -> bool {
    match node.kind() {
        METHOD_DECL
        | CONSTRUCTOR_DECL
        | COMPACT_CONSTRUCTOR_DECL
        | INITIALIZER_BLOCK
        | ENUM_CONSTANT => true,
        VARIABLE_DECLARATOR => node.parent().is_some_and(|p| p.kind() == FIELD_DECL),
        _ => false,
    }
}

/// The node of `kind` that spans `range`.
pub fn node_at(root: &SyntaxNode, kind: SyntaxKind, range: TextRange) -> Option<SyntaxNode> {
    let start = match root.covering_element(range) {
        NodeOrToken::Node(node) => node,
        NodeOrToken::Token(token) => token.parent(),
    };
    start
        .ancestors()
        .find(|n| n.kind() == kind && n.text_range() == range)
}

/// The first identifier of the node of `kind` at `range`.
pub fn first_ident(root: &SyntaxNode, kind: SyntaxKind, range: TextRange) -> Option<TextRange> {
    node_at(root, kind, range)?
        .descendants_with_tokens()
        .filter_map(NodeOrToken::into_token)
        .find(|token| token.kind() == IDENT)
        .map(|token| token.text_range())
}

/// The identifier a binding declares: that of its own name node, or of the one under it.
pub fn binding_name(root: &SyntaxNode, kind: SyntaxKind, range: TextRange) -> Option<TextRange> {
    let node = node_at(root, kind, range)?;
    let name = if node.kind() == NAME {
        node
    } else {
        node.children().find(|child| child.kind() == NAME)?
    };
    first_ident(root, NAME, name.text_range())
}
