use std::fs;

use serde_json::json;

use super::{Line, properties, read, style};

#[test]
fn lines_are_read_as_written() {
    assert_eq!(read(" [*.rs] "), Line::Section("*.rs"));
    assert_eq!(read("indent_size=2"), Line::Pair("indent_size", "2"));
    assert_eq!(read("a : b ; why"), Line::Pair("a", "b"));
    for other in ["", "# a = b", "; a = b", "nothing", "= 1"] {
        assert_eq!(read(other), Line::Other, "{other}");
    }
}

#[test]
fn nearer_and_later_rules_go_first_and_a_root_ends_the_search() {
    let dir = tempfile::tempdir().expect("temp");
    let inner = dir.path().join("project/src");
    fs::create_dir_all(&inner).expect("folders");
    let write = |at: &str, text: &str| fs::write(dir.path().join(at), text).expect("write");
    write(".editorconfig", "[*]\ncharset = latin1\n");
    write(
        "project/.editorconfig",
        "root = true\r\n[*]\r\nIndent_Size = 4\r\nend_of_line = LF\r\n[*.rs]\r\nindent_size = 8\r\n[src/*]\r\ntab_width = 3\r\n",
    );
    write(
        "project/src/.editorconfig",
        "[*.rs]\nindent_size = 2\nend_of_line = unset\n",
    );
    let found = properties(&inner.join("a.rs"));
    let found: Vec<(&str, &str)> = found
        .iter()
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .collect();
    assert_eq!(found, [("indent_size", "2"), ("tab_width", "3")]);
    let other = properties(&dir.path().join("project/a.txt"));
    assert_eq!(other["indent_size"], "4");
    assert_eq!(other["end_of_line"], "lf");
}

#[test]
fn values_become_a_style() {
    let of = |pairs: &[(&str, &str)]| {
        style(
            &pairs
                .iter()
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect(),
        )
    };
    assert_eq!(
        of(&[("indent_style", "space"), ("indent_size", "2")]),
        json!({ "tabs": false, "size": 2, "tabWidth": 2 })
    );
    assert_eq!(
        of(&[("indent_size", "tab"), ("tab_width", "8")]),
        json!({ "tabs": true, "size": 8, "tabWidth": 8 })
    );
    assert_eq!(
        of(&[
            ("charset", "utf-8-bom"),
            ("end_of_line", "crlf"),
            ("insert_final_newline", "true"),
            ("trim_trailing_whitespace", "false"),
        ]),
        json!({
            "encoding": "UTF-8", "bom": true, "lineSeparator": "crLf",
            "finalNewline": true, "trimTrailingWhitespace": false,
        })
    );
    let wrong = [
        ("indent_size", "0"),
        ("charset", "x"),
        ("insert_final_newline", "yes"),
    ];
    assert_eq!(of(&wrong), json!({}));
}
