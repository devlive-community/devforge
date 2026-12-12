use devforge_java_parser::parse;

use super::diagnostics;

/// The diagnostics of `text` as `key [covered text] params`.
fn shown(text: &str) -> Vec<String> {
    let parse = parse(text);
    diagnostics(&parse.syntax(), &parse.errors)
        .into_iter()
        .map(|d| {
            assert_eq!(d.severity, "error");
            let params: Vec<String> = d.params.iter().map(|(k, v)| format!("{k}={v}")).collect();
            format!(
                "{} [{}]@{} {}",
                d.key,
                &text[d.start as usize..d.end as usize],
                d.start,
                params.join(",")
            )
            .trim_end()
            .to_string()
        })
        .collect()
}

#[test]
fn a_missing_token_is_a_point_after_the_last_token_read() {
    assert_eq!(
        shown("class A { int x = 1 }"),
        ["syntax.expected []@19 token=;"]
    );
    assert_eq!(
        shown("class { }"),
        ["java.parse.expected-name []@5"],
        "a name is asked for in words"
    );
}

#[test]
fn skipped_text_is_covered_whole() {
    assert_eq!(
        shown("class A { } }"),
        ["java.parse.expected-declaration [}]@12"]
    );
    let text = "class A { void m() { int x = 1 +; } }";
    assert_eq!(shown(text), ["java.parse.expected-expression []@32"]);
}

#[test]
fn lexer_problems_cover_their_token() {
    assert_eq!(
        shown("class A { String s = \"open; }\n}"),
        [
            "java.lex.unterminated-string [\"open; }]@21",
            "syntax.expected []@29 token=;",
        ]
    );
    assert_eq!(
        shown("class A {} /* never closed"),
        ["java.lex.unterminated-comment [/* never closed]@11"]
    );
}

#[test]
fn clean_files_have_no_problems() {
    assert!(shown("class A { void m() { return; } }").is_empty());
    assert!(shown("").is_empty());
}
