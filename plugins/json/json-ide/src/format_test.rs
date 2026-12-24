use super::{Declined, format};

fn check(before: &str, after: &str) {
    assert_eq!(format(before, 2).as_deref(), Ok(after));
    assert_eq!(format(after, 2).as_deref(), Ok(after), "formatted again");
}

#[test]
fn members_and_items_go_on_lines_of_their_own() {
    check(
        r#"{"a":1,"b":{"c":[1,2, 3],"d":[{"e":null}],"f":{ },"g":[ ]}}"#,
        "{\n  \"a\": 1,\n  \"b\": {\n    \"c\": [1, 2, 3],\n    \"d\": [\n      {\n        \"e\": null\n      }\n    ],\n    \"f\": {},\n    \"g\": []\n  }\n}\n",
    );
}

#[test]
fn a_list_over_lines_or_too_long_has_an_item_a_line() {
    check("[1,\n2]", "[\n  1,\n  2\n]\n");
    let long = format!("[{}]", ["1234567890"; 12].join(","));
    assert_eq!(format(&long, 2).expect("formatted").lines().count(), 14);
}

#[test]
fn comments_and_empty_lines_keep_their_place() {
    check(
        "// top\n{ // open\n\n\n\n\"a\":1, // one\n\n\n\n\n/* two\n   lines */\n\"b\":[1 /* x */],\n// last\n}\n",
        "// top\n{ // open\n\n\n  \"a\": 1, // one\n\n\n  /* two\n   lines */\n  \"b\": [\n    1 /* x */\n  ],\n  // last\n}\n",
    );
    check(
        "{\"a\": 1 // c\n, \"b\": 2,}",
        "{\n  \"a\": 1 // c\n  ,\n  \"b\": 2,\n}\n",
    );
}

#[test]
fn line_endings_and_the_indentation_asked_for() {
    assert_eq!(
        format("{\r\n\"a\":1}", 4).as_deref(),
        Ok("{\r\n    \"a\": 1\r\n}\r\n")
    );
    assert_eq!(format("\u{feff}1", 2).as_deref(), Ok("\u{feff}1\n"));
    assert_eq!(format(" \n", 2).as_deref(), Ok(" \n"));
}

#[test]
fn a_file_with_errors_is_left_alone() {
    assert_eq!(format("{\"a\" 1}", 2), Err(Declined::SyntaxErrors));
    assert_eq!(format("[1", 2), Err(Declined::SyntaxErrors));
}

#[test]
fn deep_nesting_does_not_overflow() {
    let deep = format!("{}{}", "[".repeat(100), "]".repeat(100));
    assert!(format(&deep, 1).is_ok());
}
