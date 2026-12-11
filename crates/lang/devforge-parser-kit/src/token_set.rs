//! Sets of token kinds, for lookahead and error recovery.

use devforge_syntax::SyntaxKind;

/// A set of token kinds of one language. Only the kinds' local numbers count, and they must be
/// below 256: tokens come first in a language's kinds, nodes after.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TokenSet([u64; 4]);

impl TokenSet {
    pub const EMPTY: Self = Self([0; 4]);

    /// # Panics
    /// When a kind's local number is 256 or more.
    pub const fn new(kinds: &[SyntaxKind]) -> Self {
        let mut bits = [0u64; 4];
        let mut index = 0;
        while index < kinds.len() {
            let local = kinds[index].local() as usize;
            assert!(local < 256, "token kinds must be numbered below 256");
            bits[local / 64] |= 1 << (local % 64);
            index += 1;
        }
        Self(bits)
    }

    pub const fn union(self, other: Self) -> Self {
        Self([
            self.0[0] | other.0[0],
            self.0[1] | other.0[1],
            self.0[2] | other.0[2],
            self.0[3] | other.0[3],
        ])
    }

    pub const fn contains(self, kind: SyntaxKind) -> bool {
        let local = kind.local() as usize;
        local < 256 && self.0[local / 64] & (1 << (local % 64)) != 0
    }
}

#[cfg(test)]
#[path = "token_set_test.rs"]
mod tests;
