use serde_json::json;

use super::*;

#[test]
fn extensions_naming_annotations_and_code_are_providers() {
    let listed: Vec<devforge_process_sdk::Contribution> = serde_json::from_value(json!([
        { "plugin": "com.example.sample", "id": "a", "callable": true, "data": { "annotations": ["Getter", "Setter"] } },
        { "plugin": "com.example.other", "callable": true, "data": {} },
        { "plugin": "com.example.dead", "id": "b", "callable": false, "data": { "annotations": ["X"] } },
    ]))
    .expect("contributions");
    let found = providers(listed);
    assert_eq!(
        found,
        [Provider {
            plugin: "com.example.sample".into(),
            id: Some("a".into()),
            annotations: vec!["Getter".into(), "Setter".into()],
        }]
    );
}

#[test]
fn answers_are_read_and_bad_ones_ignored() {
    let members =
        answer(json!({ "types": [{ "name": "User", "members": "int getX() { return 0; }" }] }));
    assert_eq!(members.len(), 1);
    assert_eq!(members[0].name, "User");
    assert!(answer(json!({ "types": "no" })).is_empty());
    assert!(answer(json!(null)).is_empty());
}
