use devforge_java_syntax::kinds;
use devforge_parser_kit::{Language, Reparsed, reparse};
use devforge_syntax::TextSize;
use devforge_text::{TextEdit, TextRange};

use super::{Java, parse};

#[test]
fn comments_above_a_declaration_belong_to_it() {
    let tree = parse("// lone\n\n// one\n// two\nimport a;").syntax();
    let import = tree.first_child().expect("import");
    assert_eq!(import.kind(), kinds::IMPORT_DECL);
    assert_eq!(import.text(), "// one\n// two\nimport a;");
}

#[test]
fn names_relex_unless_they_act_as_keywords() {
    let edit = |text: &str, from: u32, to: u32, insert: &str| {
        let old = parse(text);
        let edit = TextEdit::replace(
            TextRange::new(TextSize::new(from), TextSize::new(to)),
            insert,
        );
        let (new, how) = reparse(&Java, &old, &edit);
        let mut expected = text.to_string();
        expected.replace_range(from as usize..to as usize, insert);
        assert_eq!(new.green, parse(&expected).green);
        how
    };
    assert_eq!(edit("import abc;", 8, 9, "x"), Reparsed::Token);
    assert_eq!(edit("import mod;", 10, 10, "ule"), Reparsed::Full);
    assert_eq!(edit("// a\nimport a;", 4, 5, "\n\n"), Reparsed::Full);
    assert!(Java.relex_token(kinds::STRING_LITERAL, "\"a\"", "\"ab\""));
}
