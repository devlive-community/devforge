use devforge_syntax::{LanguageId, SyntaxKind, TextRange};

use super::Lexed;

const WORD: SyntaxKind = SyntaxKind::new(LanguageId::new(1), 1);

#[test]
fn tokens_cover_the_text_in_order() {
    let mut lexed = Lexed::new("ab é");
    lexed.push(WORD, 2);
    lexed.push(WORD, 1);
    lexed.push(WORD, 2);
    lexed.error("test.bad");
    assert_eq!(lexed.len(), 3);
    assert_eq!(lexed.token_text(2), "é");
    assert_eq!(lexed.range(1), TextRange::new(2.into(), 3.into()));
    assert_eq!(lexed.end_of_tokens(), 5.into());
    assert_eq!(lexed.errors(), &[(2, "test.bad")]);
}

#[test]
#[should_panic(expected = "inside a character")]
fn a_token_cannot_split_a_character() {
    let mut lexed = Lexed::new("é");
    lexed.push(WORD, 1);
}
