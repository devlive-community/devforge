//! The formatting engine every language's formatter shares.
//!
//! A formatter turns a syntax tree into a [`Doc`]: text, places where a line may break, and
//! groups that either fit on one line or break all their lines. [`print`] then lays the document
//! out within a width, deciding each group's breaks, indenting broken lines and keeping no
//! whitespace at their ends. Every language's code style thus becomes a matter of building
//! documents; how lines are filled is decided once, here.
//!
//! ```
//! use devforge_format::{PrintOptions, group, indent, line, print, soft_line, text};
//!
//! let call = group([
//!     text("call("),
//!     indent([soft_line(), text("first,"), line(), text("second")]),
//!     soft_line(),
//!     text(")"),
//! ]);
//! assert_eq!(print(&call, &PrintOptions::default()), "call(first, second)");
//! let narrow = PrintOptions { width: 10, ..PrintOptions::default() };
//! assert_eq!(print(&call, &narrow), "call(\n    first,\n    second\n)");
//! ```

mod doc;
mod printer;

pub use doc::{
    Doc, GroupId, Line, align, blank_line, concat, group, group_with_id, hard_line, if_break,
    if_group_breaks, indent, line, line_suffix, literal, nil, soft_line, text,
};
pub use printer::{IndentStyle, LineEnding, PrintOptions, print};
