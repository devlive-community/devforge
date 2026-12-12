//! JSON's syntax: the kinds of its tokens and nodes, and typed views of its nodes.
//!
//! Both are generated from `json.ungram` by `cargo xtask codegen`.

#[rustfmt::skip]
#[path = "generated/kinds.rs"]
pub mod kinds;

#[rustfmt::skip]
#[path = "generated/nodes.rs"]
pub mod nodes;

pub use devforge_syntax::{AstNode, SyntaxKind, SyntaxNode, SyntaxToken};
