//! What every hand-written parser shares.
//!
//! A language brings three things:
//!
//! - a lexer, which cuts the text into [`Lexed`] tokens, whitespace and comments included;
//! - [`SyntaxRules`]: which tokens are trivia (skipped by the parser, kept in the tree) and
//!   which trivia a node takes in, such as the doc comment before a declaration;
//! - a recursive-descent grammar over a [`Parser`], which never builds the tree itself: it
//!   starts [`Marker`]s, consumes tokens and reports errors, and the parser records them as
//!   events.
//!
//! [`parse`] runs the grammar and turns its events into a green tree that covers every byte of
//! the text, whatever the grammar did: tokens it left are wrapped in an error node.
//!
//! # Recovery
//!
//! A grammar meeting a token it cannot use either stops, when the token is in the recovery set
//! its callers can go on from ([`Parser::err_recover`]), or wraps it in an error node and goes
//! on. Brackets are paired before the grammar runs: a bracketed group is skipped whole, and a
//! block opened with [`Parser::open`] ends at its own closing bracket, so one stray or missing
//! bracket does not spill over the rest of the file.
//!
//! # Editing
//!
//! A [`Language`] puts the pieces together, and [`reparse`] brings a parse up to date after an
//! edit, reusing what it can: the one token edited, else the smallest node the language can
//! parse on its own, else the whole text. Whichever way, the result is the tree and the errors
//! a full parse of the new text gives.

mod lexed;
mod parse;
mod parser;
mod reparse;
mod sink;
mod token_set;

/// A small language the tests parse.
#[cfg(test)]
#[path = "toy_test.rs"]
mod toy;

pub use lexed::Lexed;
pub use parse::{Parse, SyntaxError, SyntaxRules, Trivia, parse, parse_with_cache};
pub use parser::{CompletedMarker, Delimited, MAX_DEPTH, Marker, Parser};
pub use reparse::{Grammar, Language, Reparsed, parse_text, reparse};
pub use token_set::TokenSet;
