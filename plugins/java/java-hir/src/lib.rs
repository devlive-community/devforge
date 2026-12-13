//! Java's high-level representation, between the syntax tree and the semantic layers.
//!
//! - [`ItemTree`]: what a file declares (package, imports, module, types with their members),
//!   each item knowing its syntax node by an [`AstId`]. It holds no text offsets and nothing
//!   of the bodies, so an edit inside a method body leaves it equal: what is computed from it
//!   (name resolution, the members of a type) stays valid while the user types in a body.
//! - [`AstIdMap`]: where each [`AstId`] is in the current syntax tree.

mod ast_id;
mod item_tree;

pub use ast_id::{AstId, AstIdMap};
pub use item_tree::{
    ComponentId, ComponentItem, FieldId, FieldItem, Import, ItemTree, MethodId, MethodItem, Module,
    TypeId, TypeItem,
};
