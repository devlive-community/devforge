use std::path::Path;

use serde_json::json;

use super::{blank, produce, test_methods};

const SOURCE: &str = r#"package com.shop;

import org.junit.jupiter.api.Test;

class CartTest {
    private final String brace = "}{";

    @Test
    void addsItems() {
        if (true) { /* } */ }
    }

    @ParameterizedTest(name = "{0}")
    @ValueSource(ints = {1, 2})
    void countsItems(int n) {
    }

    void helper() {}
}
"#;

fn file() -> &'static Path {
    Path::new("/w/src/test/java/com/shop/CartTest.java")
}

#[test]
fn test_methods_are_found_with_their_lines_past_strings_and_comments() {
    let methods = test_methods(&blank(SOURCE));
    let found: Vec<(&str, usize, usize)> = methods
        .iter()
        .map(|m| (m.name.as_str(), m.first, m.last))
        .collect();
    assert_eq!(found, [("addsItems", 7, 10), ("countsItems", 12, 15)]);
}

#[test]
fn a_line_of_a_test_method_runs_it_and_any_other_line_the_class() {
    assert_eq!(
        produce(file(), SOURCE, 9),
        Some(json!({
            "name": "CartTest.addsItems",
            "options": { "scope": "method", "className": "com.shop.CartTest", "methodName": "addsItems" },
        }))
    );
    assert_eq!(
        produce(file(), SOURCE, 13).expect("on its annotations")["options"]["methodName"],
        "countsItems"
    );
    assert_eq!(
        produce(file(), SOURCE, 18),
        Some(json!({
            "name": "CartTest",
            "options": { "scope": "class", "className": "com.shop.CartTest" },
        }))
    );
}

#[test]
fn sources_without_tests_make_nothing() {
    assert_eq!(
        produce(Path::new("/w/App.java"), "class App { void run() {} }", 0),
        None
    );
    assert_eq!(produce(Path::new("/w/notes.txt"), SOURCE, 9), None);
}
