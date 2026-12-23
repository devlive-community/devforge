use serde_json::{Value, json};

use super::answer;

#[test]
fn answers_what_the_ide_asks() {
    let ask = |method, path| {
        let text = "FROM a\nENV V=1\nRUN $V\n";
        answer(
            method,
            json!({ "path": path, "version": 1, "text": text, "offset": 20 }),
        )
        .expect("answer")
    };
    assert_eq!(ask("analyze", "/p/Dockerfile")["outline"][0]["name"], "a");
    let places = ask("definition", "/p/Dockerfile");
    assert_eq!(
        places,
        json!([{ "path": "/p/Dockerfile", "start": 11, "end": 12 }])
    );
    assert_eq!(
        ask("references", "/p/Dockerfile").as_array().map(Vec::len),
        Some(2)
    );
    assert!(ask("hover", "/p/Dockerfile")["markdown"].is_string());
    let ignored = ask("analyze", "/p/Dockerfile.dockerignore");
    assert_eq!(ignored["outline"], json!([]));
    assert_eq!(
        answer("x", Value::Null).expect_err("no text").code(),
        "plugin.params.invalid"
    );
}

#[test]
fn every_problem_has_an_english_message() {
    let messages: serde_json::Map<String, Value> =
        serde_json::from_str(include_str!("../../locales/en.json")).expect("locales");
    let source = include_str!("structure.rs");
    let codes: Vec<_> = source
        .split('"')
        .filter(|piece| piece.starts_with("dockerfile."))
        .collect();
    assert_eq!(codes.len(), 5, "{codes:?}");
    for code in codes {
        assert!(messages.contains_key(code), "no English message for {code}");
    }
}
