use super::{CONTEXTUAL_KEYWORDS, kinds};

#[test]
fn keywords_and_punctuation_have_kinds() {
    assert_eq!(kinds::keyword("class"), Some(kinds::CLASS_KW));
    for word in CONTEXTUAL_KEYWORDS {
        // `var` stays a type name in the tree; the semantic layer tells it apart.
        assert_eq!(kinds::keyword(word).is_some(), *word != "var", "{word}");
    }
    assert_eq!(kinds::text(kinds::NON_SEALED_KW), Some("non-sealed"));
    assert_eq!(kinds::punctuation(">>>="), Some(kinds::USHR_EQ));
    assert_eq!(kinds::name(kinds::SOURCE_FILE), Some("SOURCE_FILE"));
    assert_eq!(kinds::IDENT.language(), kinds::LANGUAGE);
}
