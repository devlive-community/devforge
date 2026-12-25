use super::*;

#[test]
fn laying_out_changes_white_space_only() {
    let text = r#"{"b":[1,2.50,{}],"a": {"x y" : "a, b: {\"c\"}\\", "n":12345678901234567890123},"e":[ ]}"#;
    let long = laid_out(text, false).expect("JSON");
    assert_eq!(
        long,
        "{\n  \"b\": [\n    1,\n    2.50,\n    {}\n  ],\n  \"a\": {\n    \"x y\": \"a, b: {\\\"c\\\"}\\\\\",\n    \"n\": 12345678901234567890123\n  },\n  \"e\": []\n}"
    );
    let short = laid_out(&long, true).expect("JSON");
    assert_eq!(
        short,
        text.replace(": ", ":")
            .replace(" :", ":")
            .replace(", \"n", ",\"n")
            .replace("a, b:{", "a, b: {")
            .replace("[ ]", "[]")
    );
}

#[test]
fn a_mistake_is_told_with_its_place() {
    let error = laid_out("{\n  \"a\": x\n}", false).expect_err("no JSON");
    assert_eq!(error.code(), "tools.json-invalid");
    assert_eq!(serde_json::json!(error.params())["line"], "2");
}
