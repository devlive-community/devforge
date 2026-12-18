use super::*;

#[test]
fn augment_answers_members_by_type() {
    let temp = tempfile::tempdir().expect("temp");
    let answer = augment(json!({
        "path": temp.path().join("User.java"),
        "package": "shop",
        "imports": ["lombok.Getter"],
        "types": [
            { "name": "User", "kind": "class", "annotations": [{ "name": "Getter", "arguments": {} }],
              "fields": [{ "name": "name", "type": "String", "modifiers": ["private"], "annotations": [] }] },
            { "name": "Plain", "kind": "class" }
        ]
    }))
    .expect("augment");
    assert_eq!(answer["types"][0]["name"], "User");
    assert_eq!(answer["types"][0]["members"], "public String getName() {}");
    assert_eq!(answer["types"].as_array().map(Vec::len), Some(1));
    assert_eq!(
        augment(json!(7)).expect_err("bad").code(),
        "lombok.bad-request"
    );
}
