//! What every hand-written parser shares.
//!
//! A language brings three things:
//!
//! - a lexer, which cuts the text into [`Lexed`] tokens, whitespace and comments included;
//! - [`TriviaRules`]: which tokens are trivia (skipped by the parser, kept in the tree) and
//!   which trivia a node takes in, such as the doc comment before a declaration;
//! - a recursive-descent grammar over a [`Parser`], which never builds the tree itself: it
//!   starts [`Marker`]s, consumes tokens and reports errors, and the parser records them as
//!   events.
//!
//! [`parse`] runs the grammar and turns its events into a green tree that covers every byte of
//! the text, whatever the grammar did: tokens it left are wrapped in an error node.

mod lexed;
mod parse;
mod parser;
mod sink;
mod token_set;

pub use lexed::Lexed;
pub use parse::{Parse, SyntaxError, Trivia, TriviaRules, parse, parse_with_cache};
pub use parser::{CompletedMarker, Marker, Parser};
pub use token_set::TokenSet;
