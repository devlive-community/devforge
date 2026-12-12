//! Java's syntax: the kinds of its tokens and nodes, and typed views of its nodes.
//!
//! Both are generated from `java.ungram` by `cargo xtask codegen`. The grammar describes the
//! latest language level; what an older level lacks is reported by the semantic layer, so a
//! change of level never needs a new parse.

#[rustfmt::skip]
#[path = "generated/kinds.rs"]
pub mod kinds;

#[rustfmt::skip]
#[path = "generated/nodes.rs"]
pub mod nodes;

pub use devforge_syntax::{AstNode, SyntaxKind, SyntaxNode, SyntaxToken};

/// Words lexed as names that act as keywords in some places only. The parser turns them into
/// their keyword kinds where they act as one.
pub const CONTEXTUAL_KEYWORDS: &[&str] = &[
    "exports",
    "module",
    "non-sealed",
    "open",
    "opens",
    "permits",
    "provides",
    "record",
    "requires",
    "sealed",
    "to",
    "transitive",
    "uses",
    "var",
    "when",
    "with",
    "yield",
];

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
