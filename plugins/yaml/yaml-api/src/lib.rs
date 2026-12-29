//! The YAML plugin's public crate: what plugins for files written in YAML build on. Another
//! plugin reaches the YAML plugin's code through this crate only, so what lies behind it can
//! change without them.
//!
//! - [`documents`] reads the values of a file, each with its place in the text.
//! - [`place`] tells what can be written at an offset, and what stands there.
//! - [`is_plain_text`] tells whether a text needs quotes.

pub use devforge_yaml_ide::{documents, is_plain_text, place};
