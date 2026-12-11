use super::{LanguageId, SyntaxKind};

#[test]
fn kinds_keep_their_language() {
    let java = LanguageId::new(7);
    let kind = SyntaxKind::new(java, 300);
    assert_eq!(kind.language(), java);
    assert_eq!(kind.local(), 300);
    assert_eq!(SyntaxKind::from_raw(kind.raw()), kind);
    assert_ne!(kind, SyntaxKind::new(LanguageId::new(8), 300));
    assert!(SyntaxKind::ERROR.is_error());
    assert_eq!(SyntaxKind::ERROR.language(), LanguageId::COMMON);
    assert_eq!(format!("{kind:?}"), "7:300");
}
