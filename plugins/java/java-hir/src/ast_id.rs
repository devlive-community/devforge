//! Stable ids of a file's declaration nodes.
//!
//! The declarations outside bodies (imports, the module, types, enum constants, record
//! components, fields' variables, methods and constructors) are numbered in the order they are
//! written; what is inside a block, a `new` expression or a lambda is not counted. So a
//! declaration keeps its id while bodies change around it, and the item tree, which refers to
//! its declarations by these ids, stays the same.

use std::collections::HashMap;

use devforge_java_syntax::kinds::*;
use devforge_syntax::{SyntaxKind, SyntaxNode, TextRange};

/// A declaration of a file, by its place among the file's declarations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AstId(pub u32);

/// The declarations counted.
const DECLARATIONS: &[SyntaxKind] = &[
    IMPORT_DECL,
    MODULE_DECL,
    CLASS_DECL,
    INTERFACE_DECL,
    ENUM_DECL,
    RECORD_DECL,
    ANNOTATION_TYPE_DECL,
    ENUM_CONSTANT,
    RECORD_COMPONENT,
    VARIABLE_DECLARATOR,
    METHOD_DECL,
    CONSTRUCTOR_DECL,
    COMPACT_CONSTRUCTOR_DECL,
];

/// What is not looked into: bodies and expressions.
const OPAQUE: &[SyntaxKind] = &[BLOCK, NEW_EXPR, LAMBDA_EXPR];

/// Where each declaration of a file is in its syntax tree.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AstIdMap {
    /// By id: the node's kind and range.
    nodes: Vec<(SyntaxKind, TextRange)>,
    /// By where its name starts.
    by_name: HashMap<u32, AstId>,
}

impl AstIdMap {
    /// The declarations of the file whose syntax tree is `root`.
    pub fn new(root: &SyntaxNode) -> Self {
        let mut map = Self::default();
        let mut pending = vec![root.clone()];
        while let Some(node) = pending.pop() {
            let kind = node.kind();
            if OPAQUE.contains(&kind) {
                continue;
            }
            if DECLARATIONS.contains(&kind) {
                let id = AstId(u32::try_from(map.nodes.len()).unwrap_or(u32::MAX));
                map.nodes.push((kind, node.text_range()));
                if let Some(start) = name_start(&node) {
                    map.by_name.entry(start).or_insert(id);
                }
            }
            // Children in order: the stack takes them last first.
            let children: Vec<SyntaxNode> = node.children().collect();
            pending.extend(children.into_iter().rev());
        }
        map
    }

    /// The number of declarations.
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// The kind and range of the declaration `id`.
    pub fn get(&self, id: AstId) -> Option<(SyntaxKind, TextRange)> {
        self.nodes.get(usize::try_from(id.0).ok()?).copied()
    }

    /// The declaration whose name starts at `offset`.
    pub fn by_name(&self, offset: u32) -> Option<AstId> {
        self.by_name.get(&offset).copied()
    }

    /// The node of declaration `id` in the syntax tree `root` it was made from.
    pub fn node(&self, root: &SyntaxNode, id: AstId) -> Option<SyntaxNode> {
        let (kind, range) = self.get(id)?;
        root.descendants()
            .find(|node| node.kind() == kind && node.text_range() == range)
    }
}

/// Where the name of declaration `node` starts: its name's identifier, or the first token of
/// the qualified name of an import or a module.
fn name_start(node: &SyntaxNode) -> Option<u32> {
    let name = node
        .children()
        .find(|child| matches!(child.kind(), NAME | QUALIFIED_NAME))?;
    name.descendants_with_tokens()
        .filter_map(|element| element.into_token())
        .find(|token| {
            !matches!(
                token.kind(),
                WHITESPACE | LINE_COMMENT | BLOCK_COMMENT | DOC_COMMENT
            )
        })
        .map(|token| token.text_range().start().raw())
}

#[cfg(test)]
#[path = "ast_id_test.rs"]
mod tests;
