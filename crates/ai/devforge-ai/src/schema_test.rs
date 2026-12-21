use serde_json::json;

use super::problems;

#[test]
fn inputs_are_checked_against_the_subset() {
    let schema = json!({
        "type": "object",
        "properties": {
            "path": { "type": "string", "minLength": 1 },
            "line": { "type": "integer", "minimum": 1 },
            "mode": { "enum": ["a", "b"] },
            "tags": { "type": "array", "items": { "type": "string" } }
        },
        "required": ["path"],
        "additionalProperties": false
    });
    assert!(
        problems(
            &schema,
            &json!({ "path": "a.rs", "line": 3, "tags": ["x"] })
        )
        .is_empty()
    );
    assert_eq!(
        problems(&schema, &json!("a.rs")),
        ["the input must be of type object"]
    );
    assert_eq!(
        problems(
            &schema,
            &json!({ "line": 0, "mode": "c", "tags": [1], "extra": true })
        ),
        [
            "line must be at least 1",
            "mode must be one of [\"a\",\"b\"]",
            "tags[0] must be of type string",
            "the input has an unknown field \"extra\"",
            "the input is missing \"path\"",
        ]
    );
    assert_eq!(
        problems(&schema, &json!({ "path": "" })),
        ["path must have at least 1 characters"]
    );
    assert!(problems(&json!({ "weird": true }), &json!(5)).is_empty());
}
