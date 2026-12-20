use serde_json::json;

use super::canonical;

#[test]
fn keys_sort_by_bytes_and_only_quotes_and_backslashes_escape() {
    let value = json!({ "b": [1, -2, true, null], "a": "say \"hi\"\\\n", "Z": {} });
    assert_eq!(
        String::from_utf8(canonical(&value).expect("canonical")).expect("utf-8"),
        "{\"Z\":{},\"a\":\"say \\\"hi\\\"\\\\\n\",\"b\":[1,-2,true,null]}"
    );
    assert_eq!(
        canonical(&json!({ "x": 1.5 })).expect_err("float").code(),
        "tuf.canonical-number"
    );
}
