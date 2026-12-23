use serde_json::json;

use super::answer;

#[test]
fn offsets_are_those_of_the_page() {
    // Each of the first two characters is three bytes and one unit; the emoji four and two.
    let text = "/* 用户😀 */ select u. from users u";
    let at = |part: &str| {
        text[..text.find(part).expect("there")]
            .encode_utf16()
            .count()
    };
    let colored = answer("analyze", json!({ "text": text })).expect("colors");
    let of = |style: &str| {
        colored["highlights"]
            .as_array()
            .expect("styles")
            .iter()
            .find(|h| h["style"] == style)
            .expect("the style")["spans"]
            .clone()
    };
    assert_eq!(of("comment"), json!([0, at(" select")]));
    assert_eq!(
        of("keyword"),
        json!([
            at("select"),
            at("select") + 6,
            at("from users"),
            at("from users") + 4
        ])
    );
    let offset = at(" from");
    let args = json!({
        "text": text,
        "offset": offset,
        "quote": "`",
        "home": "app",
        "dialect": "mysql",
        "tables": [{ "schema": "app", "name": "users", "columns": [{ "name": "id", "type": "int" }] }],
    });
    assert_eq!(
        answer("tables", args.clone()).expect("tables"),
        json!({ "tables": [{ "schema": null, "name": "users" }] })
    );
    assert_eq!(
        answer("complete", args).expect("items"),
        json!({ "items": [
            { "label": "id", "kind": "field", "detail": "int · u", "insert": "id", "from": offset, "to": offset }
        ] })
    );
}

#[test]
fn other_methods_are_refused() {
    assert_eq!(
        answer("run", json!({})).expect_err("unknown").code(),
        "plugin.service.unsupported"
    );
}
