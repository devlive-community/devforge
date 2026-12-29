use std::path::Path;

use serde_json::json;

use super::{TestFolder, blank, classes_in, places, produce, test_methods};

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

#[test]
fn tests_of_a_nested_class_run_in_it() {
    let source = "class CartTest {\n  @Test void all() {}\n  @Nested\n  class Empty {\n    Class<?> c = Cart.class;\n\n    @Test\n    void isEmpty() {}\n  }\n  record Item(int n) {}\n}\n";
    let path = Path::new("/w/CartTest.java");
    let at = |line| produce(path, source, line).expect("made");
    assert_eq!(at(7)["options"]["className"], "CartTest$Empty");
    assert_eq!(at(7)["name"], "CartTest.Empty.isEmpty");
    assert_eq!(at(3)["options"]["className"], "CartTest$Empty");
    assert_eq!(at(9)["options"]["className"], "CartTest");
    assert_eq!(
        places(path, source),
        [
            json!({ "line": 0, "name": "CartTest", "location": { "class": "CartTest" } }),
            json!({ "line": 1, "name": "CartTest.all", "location": { "class": "CartTest", "method": "all" } }),
            json!({ "line": 3, "name": "CartTest.Empty", "location": { "class": "CartTest$Empty" } }),
            json!({ "line": 7, "name": "CartTest.Empty.isEmpty", "location": { "class": "CartTest$Empty", "method": "isEmpty" } }),
        ]
    );
}

#[test]
fn a_test_is_marked_on_the_line_of_its_name() {
    let lines: Vec<Option<u64>> = places(file(), SOURCE)
        .iter()
        .map(|place| place["line"].as_u64())
        .collect();
    assert_eq!(lines, [Some(4), Some(8), Some(14)]);
    assert!(places(Path::new("/w/App.java"), "class App {}").is_empty());
}

#[test]
fn a_folder_has_the_classes_of_its_tests() {
    let dir = tempfile::tempdir().expect("dir");
    let project = dir.path();
    std::fs::write(project.join("CartTest.java"), SOURCE).expect("written");
    std::fs::write(
        project.join("Cart.java"),
        "package com.shop;\nclass Cart {}\n",
    )
    .expect("written");
    let folder = TestFolder {
        project: project.to_path_buf(),
        path: project.to_path_buf(),
        files: vec![project.join("Cart.java"), project.join("CartTest.java")],
    };
    assert_eq!(
        classes_in(&folder),
        [("com.shop.CartTest".to_string(), "com.shop".to_string())]
    );
}
