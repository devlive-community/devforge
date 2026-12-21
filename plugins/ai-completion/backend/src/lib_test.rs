use super::{Ask, ask_at, tidy};

#[test]
fn it_asks_only_where_a_suggestion_fits() {
    // The end of a line: the rest of that line.
    assert_eq!(
        ask_at("int x = ", "\nnext"),
        Some(Ask {
            max_tokens: 96,
            stop: vec!["\n".into()]
        })
    );
    // Only closing signs after the cursor.
    assert!(ask_at("call(", ");\n").is_some());
    // An empty line: a few lines.
    assert_eq!(ask_at("{\n    ", "\n}").expect("block").stop, ["\n\n"]);
    // Code after the cursor, or the middle of a word: no.
    assert_eq!(ask_at("int ", "x = 1;\n"), None);
    assert_eq!(ask_at("pri", "nt\n"), None);
}

#[test]
fn the_answer_loses_trailing_spaces_and_the_closing_signs_already_there() {
    assert_eq!(tidy("a, b);  \n", ");\nrest").as_deref(), Some("a, b"));
    assert_eq!(tidy("return x;", "\n").as_deref(), Some("return x;"));
    assert_eq!(tidy("   \n", ""), None);
    assert_eq!(tidy(");", ");"), None);
}
