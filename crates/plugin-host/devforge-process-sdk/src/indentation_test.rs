use serde_json::json;

use super::Indentation;

#[test]
fn a_formatter_is_told_what_the_project_says() {
    let none = Indentation::of(&json!({ "text": "" }));
    assert_eq!((none, none.size_or(4)), (Indentation::default(), 4));
    let told = Indentation::of(&json!({ "indentation": { "tabs": true, "size": 2 } }));
    assert_eq!((told.tabs, told.size_or(4)), (Some(true), 2));
}
