//! The tokens a lexer cut a text into.

use devforge_syntax::{SyntaxKind, TextRange, TextSize};

/// A text and the tokens covering it, trivia included, in order and without gaps.
#[derive(Debug, Clone)]
pub struct Lexed<'a> {
    text: &'a str,
    kinds: Vec<SyntaxKind>,
    /// Where each token starts, and then where the text ends.
    starts: Vec<TextSize>,
    errors: Vec<(usize, &'static str)>,
}

impl<'a> Lexed<'a> {
    /// No tokens yet.
    ///
    /// # Panics
    /// When `text` is longer than 4 GiB.
    pub fn new(text: &'a str) -> Self {
        TextSize::of(text);
        Self {
            text,
            kinds: Vec::new(),
            starts: vec![TextSize::ZERO],
            errors: Vec::new(),
        }
    }

    /// Adds the next token, `len` bytes long.
    ///
    /// # Panics
    /// When the token would end past the text or inside a character.
    pub fn push(&mut self, kind: SyntaxKind, len: usize) {
        let start = self.end_of_tokens();
        let end = start.to_usize() + len;
        assert!(
            self.text.is_char_boundary(end),
            "token {kind:?} at {start:?} ends past the text or inside a character"
        );
        self.kinds.push(kind);
        // Within the text, so below 4 GiB.
        self.starts.push(TextSize::new(end as u32));
    }

    /// Reports a problem with the token added last, such as a string left open.
    ///
    /// # Panics
    /// Before any token was added.
    pub fn error(&mut self, code: &'static str) {
        let index = self
            .kinds
            .len()
            .checked_sub(1)
            .expect("an error needs a token");
        self.errors.push((index, code));
    }

    pub fn text(&self) -> &'a str {
        self.text
    }

    pub fn len(&self) -> usize {
        self.kinds.len()
    }

    pub fn is_empty(&self) -> bool {
        self.kinds.is_empty()
    }

    /// Where the tokens added so far end.
    pub fn end_of_tokens(&self) -> TextSize {
        *self.starts.last().unwrap_or(&TextSize::ZERO)
    }

    pub fn kind(&self, index: usize) -> SyntaxKind {
        self.kinds[index]
    }

    pub fn range(&self, index: usize) -> TextRange {
        TextRange::new(self.starts[index], self.starts[index + 1])
    }

    pub fn token_text(&self, index: usize) -> &'a str {
        &self.text[self.range(index)]
    }

    /// The lexer's problems: the index of the token and the error code.
    pub fn errors(&self) -> &[(usize, &'static str)] {
        &self.errors
    }
}

#[cfg(test)]
#[path = "lexed_test.rs"]
mod tests;
