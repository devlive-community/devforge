//! What the plugins for languages with classes share, for what the editor shows and completes
//! without a language server.
//!
//! A plugin reads a text into a [`File`]: its tokens, what it declares, its variables and
//! imports. The files of a project make a [`World`], which knows what a name stands for and what
//! type an expression has as far as the declarations say; [`service`] answers completion,
//! definition and hover from it, [`structure`] colors, folds and the outline.
//!
//! It knows no language: what differs is told by a [`Dialect`]. For languages that write no types,
//! [`dynamic`] answers instead of [`service`], with what a language can tell of an expression.

pub mod dynamic;
pub mod file;
pub mod service;
pub mod structure;
pub mod world;

pub use file::{
    Decl, Dialect, File, Import, Kind, Lexed, Local, Mistake, Param, Span, Token, TokenKind,
};
pub use world::{Found, Type, World};
