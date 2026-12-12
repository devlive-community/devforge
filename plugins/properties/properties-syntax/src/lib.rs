//! The syntax of `.properties` files: the kinds of their tokens and nodes, and typed views of
//! their nodes.
//!
//! Both are generated from `properties.ungram` by `cargo xtask codegen`.

#[rustfmt::skip]
#[path = "generated/kinds.rs"]
pub mod kinds;

#[rustfmt::skip]
#[path = "generated/nodes.rs"]
pub mod nodes;

pub use devforge_syntax::{AstNode, SyntaxKind, SyntaxNode, SyntaxToken};
