//! The properties of a file as other code reads and writes them.

use std::ops::Range;

use devforge_properties_parser::unescape;
use devforge_properties_syntax::kinds::{COLON, EQ, KEY, PROPERTY, VALUE};
use devforge_syntax::NodeOrToken;

/// One property: what its key and value stand for, and where they are written, in bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub key: String,
    pub value: String,
    pub key_range: Range<usize>,
    /// Empty, where a value would go, when there is none.
    pub value_range: Range<usize>,
    /// Whether something stands between the key and where a value goes.
    pub separated: bool,
}

/// The properties of `text`, in order; ones without a key are left out.
pub fn entries(text: &str) -> Vec<Entry> {
    let root = devforge_properties_parser::parse(text).syntax();
    root.descendants()
        .filter(|node| node.kind() == PROPERTY)
        .filter_map(|node| {
            let tokens: Vec<_> = node
                .children_with_tokens()
                .filter_map(NodeOrToken::into_token)
                .collect();
            let range = |token: &devforge_syntax::SyntaxToken| {
                usize::from(token.text_range().start())..usize::from(token.text_range().end())
            };
            let key = tokens.iter().find(|token| token.kind() == KEY)?;
            let sign = tokens.iter().find(|t| t.kind() == EQ || t.kind() == COLON);
            let value = tokens.iter().find(|token| token.kind() == VALUE);
            let key_range = range(key);
            let after = sign.map_or(key_range.end, |sign| range(sign).end);
            Some(Entry {
                key: unescape(key.text()),
                value: value.map(|v| unescape(v.text())).unwrap_or_default(),
                value_range: value.map_or(after..after, range),
                separated: sign.is_some() || value.is_some(),
                key_range,
            })
        })
        .collect()
}

/// `key` as a file writes it; `ascii`: what is not ASCII as `\uXXXX`.
pub fn escape_key(key: &str, ascii: bool) -> String {
    let mut out = String::with_capacity(key.len());
    for c in key.chars() {
        if matches!(c, ' ' | '=' | ':' | '#' | '!') {
            out.push('\\');
        }
        push(&mut out, c, ascii);
    }
    out
}

/// `value` as a file writes it; `ascii`: what is not ASCII as `\uXXXX`.
pub fn escape_value(value: &str, ascii: bool) -> String {
    let mut out = String::with_capacity(value.len());
    for (at, c) in value.char_indices() {
        if at == 0 && c == ' ' {
            out.push('\\');
        }
        push(&mut out, c, ascii);
    }
    out
}

fn push(out: &mut String, c: char, ascii: bool) {
    match c {
        '\\' => out.push_str("\\\\"),
        '\n' => out.push_str("\\n"),
        '\r' => out.push_str("\\r"),
        '\t' => out.push_str("\\t"),
        '\u{c}' => out.push_str("\\f"),
        c if c.is_ascii() || !ascii => out.push(c),
        c => {
            let mut units = [0; 2];
            for unit in c.encode_utf16(&mut units) {
                out.push_str(&format!("\\u{unit:04x}"));
            }
        }
    }
}

#[cfg(test)]
#[path = "entries_test.rs"]
mod tests;
