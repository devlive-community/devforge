use devforge_java_syntax::kinds;

use super::lex;

/// The tokens of `text`, trivia left out, as `KIND text`, with problems after `!`.
fn tokens(text: &str) -> Vec<String> {
    let lexed = lex(text);
    let mut out = Vec::new();
    for index in 0..lexed.len() {
        let kind = lexed.kind(index);
        if kind == kinds::WHITESPACE {
            continue;
        }
        let mut line = format!(
            "{} {}",
            kinds::name(kind).unwrap_or("?"),
            lexed.token_text(index)
        );
        for (_, code) in lexed.errors().iter().filter(|(at, _)| *at == index) {
            line.push_str(&format!(" !{code}"));
        }
        out.push(line);
    }
    out
}

#[test]
fn words_are_keywords_or_names() {
    assert_eq!(
        tokens("class record var x non-sealed $y _ ünï"),
        [
            "CLASS_KW class",
            "IDENT record",
            "IDENT var",
            "IDENT x",
            "IDENT non",
            "MINUS -",
            "IDENT sealed",
            "IDENT $y",
            "IDENT _",
            "IDENT ünï",
        ]
    );
}

#[test]
fn angle_brackets_stay_single() {
    assert_eq!(
        tokens("a>>>=b >= c<<=d -> :: ... ."),
        [
            "IDENT a",
            "R_ANGLE >",
            "R_ANGLE >",
            "R_ANGLE >",
            "EQ =",
            "IDENT b",
            "R_ANGLE >",
            "EQ =",
            "IDENT c",
            "SHL_EQ <<=",
            "IDENT d",
            "ARROW ->",
            "COLON2 ::",
            "DOT3 ...",
            "DOT .",
        ]
    );
}

#[test]
fn reads_every_number_form() {
    let numbers = "0 1_000 42L 0x1F 0XcafeL 0b1010 0B1L 077 3.14 3.14f 1e10 1E-3d .5 1. 2d 7F \
                   0x1.8p3 0x.8P-2f";
    assert_eq!(
        tokens(numbers),
        [
            "INT_LITERAL 0",
            "INT_LITERAL 1_000",
            "LONG_LITERAL 42L",
            "INT_LITERAL 0x1F",
            "LONG_LITERAL 0XcafeL",
            "INT_LITERAL 0b1010",
            "LONG_LITERAL 0B1L",
            "INT_LITERAL 077",
            "DOUBLE_LITERAL 3.14",
            "FLOAT_LITERAL 3.14f",
            "DOUBLE_LITERAL 1e10",
            "DOUBLE_LITERAL 1E-3d",
            "DOUBLE_LITERAL .5",
            "DOUBLE_LITERAL 1.",
            "DOUBLE_LITERAL 2d",
            "FLOAT_LITERAL 7F",
            "DOUBLE_LITERAL 0x1.8p3",
            "FLOAT_LITERAL 0x.8P-2f",
        ]
    );
    assert_eq!(
        tokens("1e 0x 0b 0x1.8 12abc"),
        [
            "DOUBLE_LITERAL 1e !java.lex.malformed-number",
            "INT_LITERAL 0x !java.lex.malformed-number",
            "INT_LITERAL 0b !java.lex.malformed-number",
            "DOUBLE_LITERAL 0x1.8 !java.lex.malformed-number",
            "INT_LITERAL 12abc !java.lex.malformed-number",
        ]
    );
}

#[test]
fn reads_characters_and_strings() {
    assert_eq!(
        tokens(r#"'a' '\n' '\'' '\u0041' "a\"b" "\101\7" '' 'ab' "\q""#),
        [
            "CHAR_LITERAL 'a'",
            r"CHAR_LITERAL '\n'",
            r"CHAR_LITERAL '\''",
            r"CHAR_LITERAL '\u0041'",
            r#"STRING_LITERAL "a\"b""#,
            r#"STRING_LITERAL "\101\7""#,
            "CHAR_LITERAL '' !java.lex.empty-char",
            "CHAR_LITERAL 'ab' !java.lex.char-too-long",
            r#"STRING_LITERAL "\q" !java.lex.bad-escape"#,
        ]
    );
    // A string stops at the end of its line.
    assert_eq!(
        tokens("\"open\nx"),
        [
            "STRING_LITERAL \"open !java.lex.unterminated-string",
            "IDENT x"
        ]
    );
}

#[test]
fn reads_text_blocks() {
    let text = "s = \"\"\"\n  a \"quoted\" \\\"\"\" line \\\n  b\n  \"\"\";";
    assert_eq!(
        tokens(text),
        [
            "IDENT s",
            "EQ =",
            "TEXT_BLOCK \"\"\"\n  a \"quoted\" \\\"\"\" line \\\n  b\n  \"\"\"",
            "SEMICOLON ;",
        ]
    );
    assert_eq!(
        tokens("\"\"\"x\"\"\""),
        ["TEXT_BLOCK \"\"\"x\"\"\" !java.lex.text-block-opening"]
    );
    // An unclosed block stops before the next declaration.
    let open = "String s = \"\"\"\n  {\n  }\n  public void next() {}";
    let lexed = tokens(open);
    assert_eq!(
        lexed[3],
        "TEXT_BLOCK \"\"\"\n  {\n  }\n !java.lex.unterminated-text-block"
    );
    assert_eq!(lexed[4], "PUBLIC_KW public");
}

#[test]
fn reads_comments() {
    assert_eq!(
        tokens("// line\n/* block */ /** doc */ /**/ /* open"),
        [
            "LINE_COMMENT // line",
            "BLOCK_COMMENT /* block */",
            "DOC_COMMENT /** doc */",
            "BLOCK_COMMENT /**/",
            "BLOCK_COMMENT /* open !java.lex.unterminated-comment",
        ]
    );
}

#[test]
fn unicode_escapes_come_first() {
    assert_eq!(
        tokens(r"\u0063lass \u0041b"),
        [r"CLASS_KW \u0063lass", r"IDENT \u0041b"]
    );
    // An escaped line break ends a line comment.
    assert_eq!(
        tokens(r"// note \u000a int x;"),
        [
            r"LINE_COMMENT // note ",
            "INT_KW int",
            "IDENT x",
            "SEMICOLON ;"
        ]
    );
    assert_eq!(
        tokens(r"\u12"),
        [
            r"UNKNOWN \ !java.lex.bad-unicode-escape !java.lex.unknown-character",
            "IDENT u12"
        ]
    );
    assert_eq!(tokens("#"), ["UNKNOWN # !java.lex.unknown-character"]);
}

/// A small, repeatable source of numbers.
struct Lcg(u64);

impl Lcg {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 33) % n as u64) as usize
    }
}

#[test]
fn any_text_is_covered_without_panics() {
    let pieces = [
        "class", " ", "\n", "\"", "\"\"\"", "'", "\\", "u", "\\u00", "0041", "/", "*", "0x", "1",
        ".", "e", "_", "é", "😀", ">", "=", "\r", "#", "@", "{", "}", "public ",
    ];
    let mut rng = Lcg(5);
    for _ in 0..3000 {
        let text: String = (0..rng.below(40))
            .map(|_| pieces[rng.below(pieces.len())])
            .collect();
        let lexed = lex(&text);
        let covered: usize = (0..lexed.len())
            .map(|i| lexed.range(i).len().to_usize())
            .sum();
        assert_eq!(covered, text.len(), "{text:?}");
        assert!(
            (0..lexed.len()).all(|i| !lexed.range(i).is_empty()),
            "{text:?}"
        );
    }
}
