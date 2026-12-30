use super::{complete, hover};

/// The labels offered where `|` is in `text`.
fn offered(text: &str) -> Vec<String> {
    let offset = text.find('|').expect("a cursor");
    complete(&text.replace('|', ""), offset)
        .iter()
        .map(|item| item["label"].as_str().expect("label").to_string())
        .collect()
}

#[test]
fn keys_are_offered_where_they_belong_and_once() {
    assert_eq!(offered("|"), ["root"]);
    let keys =
        offered("root = true\n[*]\ncharset = utf-8\nind|\nend_of_line = lf\n[*.md]\ntab_width = 2");
    assert!(keys.contains(&"indent_size".to_string()) && keys.contains(&"tab_width".to_string()));
    for not in ["root", "charset", "end_of_line"] {
        assert!(!keys.contains(&not.to_string()), "{not}");
    }
    assert!(offered("# in|").is_empty());
}

#[test]
fn values_are_those_of_the_key() {
    assert_eq!(
        offered("[*]\nEnd_Of_Line = |"),
        ["lf", "crlf", "cr", "unset"]
    );
    assert_eq!(offered("[*]\ninsert_final_newline=t|")[0], "true");
    assert!(offered("[*]\nunknown = |").is_empty());
    let text = "[*]\ncharset = ut";
    let item = &complete(text, text.len())[0];
    assert_eq!(
        (item["start"].as_u64(), item["insert"].as_str()),
        (Some(14), Some("utf-8"))
    );
}

#[test]
fn a_bracket_that_is_there_is_not_written_twice() {
    assert_eq!(complete("[]", 1)[0]["insert"], "[*");
    assert_eq!(complete("[", 1)[0]["insert"], "[*]");
}

#[test]
fn a_key_is_explained() {
    let text = "[*]\n  indent_style = tab\n";
    let found = hover(text, 8).expect("hover");
    assert_eq!(
        (found["start"].as_u64(), found["end"].as_u64()),
        (Some(6), Some(18))
    );
    assert!(hover(text, 22).is_none());
    assert!(hover("[*]\nother = 1", 5).is_none());
}
