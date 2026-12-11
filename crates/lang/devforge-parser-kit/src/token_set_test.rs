use devforge_syntax::{LanguageId, SyntaxKind};

use super::TokenSet;

const fn kind(local: u16) -> SyntaxKind {
    SyntaxKind::new(LanguageId::new(1), local)
}

#[test]
fn holds_the_kinds_it_was_made_of() {
    const SET: TokenSet = TokenSet::new(&[kind(3), kind(64), kind(255)]);
    assert!(SET.contains(kind(3)));
    assert!(SET.contains(kind(64)));
    assert!(SET.contains(kind(255)));
    assert!(!SET.contains(kind(4)));
    assert!(!SET.contains(kind(300)));
    let both = SET.union(TokenSet::new(&[kind(4)]));
    assert!(both.contains(kind(4)) && both.contains(kind(3)));
    assert!(!TokenSet::EMPTY.contains(kind(0)));
}
