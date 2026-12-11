//! Kinds of nodes and tokens, in one space per language.

use std::fmt;

/// A language's share of the [`SyntaxKind`] space. Each language picks its own, once, and
/// keeps it: kinds end up in caches and indexes.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct LanguageId(u16);

impl LanguageId {
    /// The kinds every language shares, such as [`SyntaxKind::ERROR`].
    pub const COMMON: Self = Self(0);

    pub const fn new(raw: u16) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> u16 {
        self.0
    }
}

impl fmt::Debug for LanguageId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "lang#{}", self.0)
    }
}

/// What a node or token is: a language and a number of that language's own.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SyntaxKind(u32);

impl SyntaxKind {
    /// Input the parser could not place, wrapped so that the tree still covers every byte.
    pub const ERROR: Self = Self::new(LanguageId::COMMON, 0);

    /// What a parser sees past the last token. Never part of a tree.
    pub const EOF: Self = Self::new(LanguageId::COMMON, 1);

    pub const fn new(language: LanguageId, local: u16) -> Self {
        Self(((language.0 as u32) << 16) | local as u32)
    }

    pub const fn language(self) -> LanguageId {
        LanguageId((self.0 >> 16) as u16)
    }

    /// The number within its language.
    pub const fn local(self) -> u16 {
        (self.0 & 0xFFFF) as u16
    }

    /// The kind as one number, unique across languages.
    pub const fn raw(self) -> u32 {
        self.0
    }

    pub const fn from_raw(raw: u32) -> Self {
        Self(raw)
    }

    pub const fn is_error(self) -> bool {
        self.0 == Self::ERROR.0
    }
}

impl fmt::Debug for SyntaxKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_error() {
            f.write_str("ERROR")
        } else if *self == Self::EOF {
            f.write_str("EOF")
        } else {
            write!(f, "{}:{}", self.language().0, self.local())
        }
    }
}

#[cfg(test)]
#[path = "kind_test.rs"]
mod tests;
