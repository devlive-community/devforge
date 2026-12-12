use devforge_properties_syntax::kinds;

use super::lex;

fn tokens(text: &str) -> (Vec<String>, Vec<&'static str>) {
    let lexed = lex(text);
    let tokens = (0..lexed.len())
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
fn keys_separators_values_and_comments() {
    let (tokens, errors) = tokens("# c\n  a.b = 1\nc:2\r\nd e f\n! x\nnokey\n=v\n");
    assert_eq!(
        tokens,
        [
            "COMMENT:# c",
            "NEWLINE:\n",
            "WHITESPACE:  ",
            "KEY:a.b",
            "WHITESPACE: ",
            "EQ:=",
            "WHITESPACE: ",
            "VALUE:1",
            "NEWLINE:\n",
            "KEY:c",
            "COLON::",
            "VALUE:2",
            "NEWLINE:\r\n",
            "KEY:d",
            "WHITESPACE: ",
            "VALUE:e f",
            "NEWLINE:\n",
            "COMMENT:! x",
            "NEWLINE:\n",
            "KEY:nokey",
            "NEWLINE:\n",
            "EQ:=",
            "VALUE:v",
            "NEWLINE:\n",
        ]
    );
    assert!(errors.is_empty());
}

#[test]
fn escapes_and_continued_lines_stay_in_their_token() {
    let (tokens, errors) = tokens("a\\=b\\ c=x\\\n    y\\\\\nz=\\u12\n");
    assert_eq!(
        tokens,
        [
            "KEY:a\\=b\\ c",
            "EQ:=",
            "VALUE:x\\\n    y\\\\",
            "NEWLINE:\n",
            "KEY:z",
            "EQ:=",
            "VALUE:\\u12",
            "NEWLINE:\n",
        ]
    );
    assert_eq!(errors, ["properties.bad-unicode-escape"]);
}
