use devforge_json_syntax::kinds;

use super::lex;

fn tokens(text: &str) -> (Vec<String>, Vec<&'static str>) {
    let lexed = lex(text);
    let tokens = (0..lexed.len())
        .filter(|&i| lexed.kind(i) != kinds::WHITESPACE)
        .map(|i| {
            format!(
                "{}:{}",
                kinds::name(lexed.kind(i)).unwrap_or("?"),
                lexed.token_text(i)
            )
        })
        .collect();
    (
        tokens,
        lexed.errors().iter().map(|&(_, code)| code).collect(),
    )
}

#[test]
fn json_and_comments() {
    let (tokens, errors) =
        tokens("// c\n{\"a\\n\\u00e9\": [-1.5e+3, 0, true, null], /* b */ \"x\": {}}");
    assert_eq!(
        tokens,
        [
            "COMMENT:// c",
            "L_CURLY:{",
            "STRING:\"a\\n\\u00e9\"",
            "COLON::",
            "L_BRACK:[",
            "NUMBER:-1.5e+3",
            "COMMA:,",
            "NUMBER:0",
            "COMMA:,",
            "WORD:true",
            "COMMA:,",
            "WORD:null",
            "R_BRACK:]",
            "COMMA:,",
            "COMMENT:/* b */",
            "STRING:\"x\"",
            "COLON::",
            "L_CURLY:{",
            "R_CURLY:}",
            "R_CURLY:}",
        ]
    );
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn what_json_does_not_allow_is_one_token_with_its_problem() {
    for (text, token, error) in [
        ("01", "NUMBER:01", "json.bad-number"),
        ("+1", "NUMBER:+1", "json.bad-number"),
        (".5", "NUMBER:.5", "json.bad-number"),
        ("1.", "NUMBER:1.", "json.bad-number"),
        ("0x1F", "NUMBER:0x1F", "json.bad-number"),
        ("1e", "NUMBER:1e", "json.bad-number"),
        ("'a'", "STRING:'a'", "json.single-quoted"),
        ("\"a\\x\"", "STRING:\"a\\x\"", "json.bad-escape"),
        ("\"a\\u12\"", "STRING:\"a\\u12\"", "json.bad-escape"),
        ("\"a\tb\"", "STRING:\"a\tb\"", "json.control-character"),
        ("\"open", "STRING:\"open", "json.unterminated-string"),
        ("/* open", "COMMENT:/* open", "json.unterminated-comment"),
        ("#", "WORD:#", "json.unexpected-character"),
    ] {
        assert_eq!(
            tokens(text),
            (vec![token.to_string()], vec![error]),
            "{text}"
        );
    }
}

#[test]
fn a_string_ends_with_its_line_when_not_closed() {
    let (tokens, errors) = tokens("\"a\n1");
    assert_eq!(tokens, ["STRING:\"a", "NUMBER:1"]);
    assert_eq!(errors, ["json.unterminated-string"]);
}
