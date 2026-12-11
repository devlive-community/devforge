//! Lossless syntax trees shared by every language.
//!
//! A tree is built twice over:
//!
//! - The **green tree** ([`GreenNode`], [`GreenToken`]) is immutable, knows no positions and can
//!   be shared between trees: an edit makes a new root that reuses every untouched subtree.
//!   Tokens hold their text, so the tree keeps every byte of the source, whitespace, comments
//!   and broken input included. [`GreenNodeBuilder`] builds one; a [`NodeCache`] makes equal
//!   tokens and small nodes one shared value.
//! - The **red tree** ([`SyntaxNode`], [`SyntaxToken`]) is a cursor over a green tree that adds
//!   parents and absolute offsets. Red nodes are made as the tree is walked, and are cheap to
//!   clone and to send to other threads.
//!
//! Every language owns its own [`SyntaxKind`] space ([`LanguageId`] plus a local number), so
//! trees of several languages can be put together, as when one language is injected into a
//! string of another.
//!
//! On top, [`ast`] gives typed views of nodes, generated per language from its grammar.

// Generated code names this crate by its name, also in this crate's own tests.
#[cfg(test)]
extern crate self as devforge_syntax;

pub mod ast;
mod builder;
mod cache;
mod green;
mod kind;
mod red;

pub use ast::AstNode;
pub use builder::{Checkpoint, GreenNodeBuilder};
pub use cache::NodeCache;
pub use devforge_text::{TextRange, TextSize};
pub use green::{GreenChild, GreenElement, GreenNode, GreenToken};
pub use kind::{LanguageId, SyntaxKind};
pub use red::{
    NodeOrToken, PreorderWithTokens, SyntaxElement, SyntaxNode, SyntaxToken, TokenAtOffset,
    WalkEvent,
};
