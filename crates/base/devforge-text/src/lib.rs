//! Text primitives used by the editor, syntax trees and the protocol.
//!
//! Offsets are UTF-8 byte offsets ([`TextSize`]). The frontend speaks UTF-16 columns, so
//! [`LineIndex`] converts between the two at the protocol boundary.

mod buffer;
mod line_index;
mod range;

pub use buffer::{TextBuffer, TextEdit};
pub use line_index::{LineCol, LineIndex, Utf16LineCol};
pub use range::{TextRange, TextSize};
