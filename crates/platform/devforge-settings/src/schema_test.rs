use serde_json::json;

use super::validate;

fn rule_of(schema: serde_json::Value, value: serde_json::Value) -> Option<String> {
    validate(&schema, &value).err().map(|error| {
        let params = serde_json::to_value(&error).expect("serialize");
        format!(
            "{}@{}",
            params["params"]["rule"].as_str().unwrap_or_default(),
            params["params"]["path"].as_str().unwrap_or_default()
        )
    })
}

#[test]
fn validates_scalars() {
    let tab = json!({ "type": "integer", "minimum": 1, "maximum": 16 });
    assert_eq!(rule_of(tab.clone(), json!(4)), None);
    assert_eq!(rule_of(tab.clone(), json!(0)), Some("minimum@$".into()));
    assert_eq!(rule_of(tab, json!(2.5)), Some("type@$".into()));
    let mode = json!({ "enum": ["off", "on", "auto"] });
    assert_eq!(rule_of(mode, json!("sometimes")), Some("enum@$".into()));
    let name = json!({ "type": ["string", "null"], "maxLength": 3 });
    assert_eq!(rule_of(name.clone(), json!(null)), None);
    assert_eq!(rule_of(name, json!("abcd")), Some("maxLength@$".into()));
    assert_eq!(
        rule_of(json!({ "multipleOf": 0.5 }), json!(1.25)),
        Some("multipleOf@$".into())
    );
}

#[test]
fn validates_nested_structures_with_paths() {
    let schema = json!({
        "type": "object",
        "required": ["url"],
        "additionalProperties": false,
        "properties": {
            "url": { "type": "string", "minLength": 1 },
            "mirrors": {
                "type": "array",
                "uniqueItems": true,
                "items": { "type": "string" }
            }
        }
    });
    assert_eq!(
        rule_of(schema.clone(), json!({ "url": "https://repo" })),
        None
    );
    assert_eq!(
        rule_of(schema.clone(), json!({})),
        Some("required@$.url".into())
    );
    assert_eq!(
        rule_of(schema.clone(), json!({ "url": "x", "proxy": 1 })),
        Some("additionalProperties@$.proxy".into())
    );
    assert_eq!(
        rule_of(schema.clone(), json!({ "url": "x", "mirrors": ["a", 3] })),
        Some("type@$.mirrors[1]".into())
    );
    assert_eq!(
        rule_of(schema, json!({ "url": "x", "mirrors": ["a", "a"] })),
        Some("uniqueItems@$.mirrors[1]".into())
    );
}

#[test]
fn supports_any_of_and_one_of() {
    let schema = json!({ "anyOf": [{ "type": "integer" }, { "const": "auto" }] });
    assert_eq!(rule_of(schema.clone(), json!("auto")), None);
    assert_eq!(rule_of(schema, json!("manual")), Some("anyOf@$".into()));
    let ambiguous = json!({ "oneOf": [{ "type": "number" }, { "type": "integer" }] });
    assert_eq!(rule_of(ambiguous, json!(3)), Some("oneOf@$".into()));
}
