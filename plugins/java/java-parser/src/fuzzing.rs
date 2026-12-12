//! The checks the fuzz targets make, here so that the stable test suite runs them too.
//!
//! Each takes whatever input a fuzzer comes up with and panics when a promise breaks: the
//! lexer covers its text exactly; the parser keeps every byte and reports problems inside the
//! text; parsing again after an edit gives what a full parse of the new text gives.

use devforge_parser_kit::reparse;
use devforge_syntax::TextSize;
use devforge_text::{TextEdit, TextRange};

use crate::{Java, parse};

/// The tokens of `text` follow one another, none empty, and cover it exactly.
pub fn check_lex(text: &str) {
    let lexed = devforge_java_lexer::lex(text);
    let mut end = TextSize::ZERO;
    for index in 0..lexed.len() {
        let range = lexed.range(index);
        assert_eq!(
            range.start(),
            end,
            "token {index} does not start where the last ended"
        );
        assert!(!range.is_empty(), "token {index} is empty");
        end = range.end();
    }
    assert_eq!(end, TextSize::of(text), "the tokens do not cover the text");
    for &(index, code) in lexed.errors() {
        assert!(
            index < lexed.len(),
            "{code} on token {index}, past the last"
        );
    }
}

/// The tree of `text` holds it byte for byte, and every problem lies inside it.
pub fn check_parse(text: &str) {
    let parse = parse(text);
    assert_eq!(parse.syntax().text(), text, "the tree lost or added text");
    for error in &parse.errors {
        assert!(error.offset <= TextSize::of(text), "{error:?} past the end");
    }
}

/// Inserts that typing makes, and that change how text pairs up.
const INSERTS: [&str; 16] = [
    "", "a", " ", "\n", "{", "}", "(", ")", ";", "\"", "/*", "*/", "<", ">", "->", "x.y(",
];

/// Reads an edit and a text from `data`, and checks that parsing the text again after the
/// edit gives what a full parse of the edited text gives: the same tree, the same problems.
///
/// The first four bytes choose the edit (where it starts, how much it replaces, what it
/// inserts); the rest, read as UTF-8 with anything else replaced, is the text.
pub fn check_reparse(data: &[u8]) {
    let Some((head, rest)) = data.split_first_chunk::<4>() else {
        return;
    };
    let text = String::from_utf8_lossy(rest);
    let mut from = usize::from(u16::from_le_bytes([head[0], head[1]])) % (text.len() + 1);
    while !text.is_char_boundary(from) {
        from -= 1;
    }
    let mut to = (from + usize::from(head[2] % 8)).min(text.len());
    while !text.is_char_boundary(to) {
        to += 1;
    }
    let insert = INSERTS[usize::from(head[3]) % INSERTS.len()];
    let size = |offset: usize| TextSize::new(u32::try_from(offset).expect("text under 4 GiB"));
    let edit = TextEdit::replace(TextRange::new(size(from), size(to)), insert);
    let old = parse(&text);
    let (new, how) = reparse(&Java, &old, &edit);
    let mut edited = text.into_owned();
    edited.replace_range(from..to, insert);
    let expected = parse(&edited);
    assert_eq!(new.green, expected.green, "tree after {edit:?} ({how:?})");
    assert_eq!(
        new.errors, expected.errors,
        "problems after {edit:?} ({how:?})"
    );
}

#[cfg(test)]
#[path = "fuzzing_test.rs"]
mod tests;
