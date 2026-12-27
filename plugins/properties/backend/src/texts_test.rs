use super::*;

fn file<'a>(format: Format, text: &'a str) -> File<'a> {
    File {
        format,
        language: "de",
        text,
    }
}

fn texts(format: Format, text: &str) -> Vec<(String, String)> {
    let all = file(format, text).entries();
    all.into_iter().map(|e| (e.key, e.value)).collect()
}

fn pairs(all: &[(&str, &str)]) -> Vec<(String, String)> {
    let own = |(k, v): &(&str, &str)| (k.to_string(), v.to_string());
    all.iter().map(own).collect()
}

fn set(format: Format, text: &str, key: &str, value: &str, order: &[&str]) -> String {
    let order: Vec<String> = order.iter().map(ToString::to_string).collect();
    let set = file(format, text).set(key, value, &order, false);
    set.expect("a file that can be changed")
}

const JSON: &str = r#"{
  "hello": "Hallo \"du\"",
  "order": {
    "paid": "Bezahlt",
    "lines": ["a", {"b": 1}],
    "deep": { "x": "X" }
  },
  "count": 3
}
"#;

#[test]
fn json_is_read_and_changed_in_place() {
    use Format::Json;
    let wanted = [
        ("hello", "Hallo \"du\""),
        ("order.paid", "Bezahlt"),
        ("order.deep.x", "X"),
    ];
    assert_eq!(texts(Json, JSON), pairs(&wanted));
    assert_eq!(
        set(Json, JSON, "order.paid", "é\n", &[]),
        JSON.replace("\"Bezahlt\"", "\"é\\n\"")
    );
    assert_eq!(
        set(Json, JSON, "order.open", "O", &["order.paid", "order.open"]),
        JSON.replace("\"Bezahlt\",", "\"Bezahlt\",\n    \"open\": \"O\",")
    );
    assert_eq!(
        set(Json, JSON, "a.b.c", "C", &["a.b.c", "hello"]),
        JSON.replacen(
            "  \"hello\"",
            "  \"a\": {\n    \"b\": {\n      \"c\": \"C\"\n    }\n  },\n  \"hello\"",
            1
        )
    );
    assert_eq!(
        set(Json, JSON, "order.deep.y", "Y", &[]),
        JSON.replace("\"x\": \"X\"", "\"x\": \"X\", \"y\": \"Y\"")
    );
    assert_eq!(set(Json, "{}\n", "a", "A", &[]), "{\n  \"a\": \"A\"\n}\n");
    assert_eq!(set(Json, "", "a", "A", &[]), "{\n  \"a\": \"A\"\n}\n");
    assert_eq!(
        set(Json, "{\"a\":\"A\"}", "b", "B", &[]),
        "{\"a\":\"A\", \"b\": \"B\"}"
    );
    // Keys with dots stay as the file has them.
    assert_eq!(
        set(Json, "{\n\t\"a.b\": \"\"\n}", "a.c", "C", &[]),
        "{\n\t\"a.b\": \"\",\n\t\"a.c\": \"C\"\n}"
    );
    let refused = |key: &str| file(Json, JSON).set(key, "x", &[], false);
    assert_eq!(refused("order"), Err(Refused::Taken("order".into())));
    assert_eq!(refused("hello.you"), Err(Refused::Taken("hello".into())));
    assert_eq!(
        file(Json, "{\"a\": }").set("a", "x", &[], false),
        Err(Refused::Broken)
    );
    for broken in [
        "{\"a\"",
        "{\"a\":\"\\",
        "[1]",
        "{\"a\":[1}",
        "{} x",
        "{\"a\":\"é\\",
    ] {
        assert_eq!(texts(Json, broken), []);
    }
}

#[test]
fn json_loses_and_renames_keys() {
    let remove = |text: &str, key: &str| file(Format::Json, text).remove(key).expect("there");
    assert_eq!(
        remove(JSON, "hello"),
        JSON.replace("\"hello\": \"Hallo \\\"du\\\"\",\n  ", "")
    );
    // The map would be empty.
    assert_eq!(
        remove(JSON, "order.deep.x"),
        JSON.replace(",\n    \"deep\": { \"x\": \"X\" }", "")
    );
    assert_eq!(remove("{\n  \"a\": \"A\"\n}\n", "a"), "{}\n");
    assert_eq!(
        remove("{\"a\": \"1\", \"b\": \"\", \"a\": \"2\"}", "a"),
        "{\"b\": \"\"}"
    );
    assert_eq!(file(Format::Json, JSON).remove("order"), None);

    let rename = |text: &str, key: &str, to: &str| file(Format::Json, text).rename(key, to);
    assert_eq!(
        rename(JSON, "order.paid", "order.done"),
        Some(Ok(JSON.replace("\"paid\"", "\"done\"")))
    );
    let moved = rename(JSON, "order.deep.x", "thanks")
        .expect("there")
        .expect("moved");
    let wanted = pairs(&[
        ("hello", "Hallo \"du\""),
        ("order.paid", "Bezahlt"),
        ("thanks", "X"),
    ]);
    assert_eq!(texts(Format::Json, &moved), wanted);
    assert!(
        serde_json::from_str::<serde_json::Value>(&moved).is_ok(),
        "{moved}"
    );
    assert_eq!(
        rename("{\"a.b\": \"\"}", "a.b", "c.d.e"),
        Some(Ok("{\"c.d.e\": \"\"}".into()))
    );
    assert_eq!(rename(JSON, "gone", "x"), None);
}

const YAML: &str = "# Texts
de:
  hello: Hallo   # greeting
  quoted: 'it''s'
  order:
    paid: \"Bezahlt\\n\"
    list:
      - a: 1
      - b
    long: |
      one
        two
  empty:
  link: http://x.y/#z
";

#[test]
fn yaml_is_read_and_changed_in_place() {
    use Format::Yaml;
    let wanted = [
        ("hello", "Hallo"),
        ("quoted", "it's"),
        ("order.paid", "Bezahlt\n"),
        ("order.long", "one\n  two"),
        ("empty", ""),
        ("link", "http://x.y/#z"),
    ];
    assert_eq!(texts(Yaml, YAML), pairs(&wanted));
    assert!(file(Yaml, YAML).rooted());
    assert_eq!(
        set(Yaml, YAML, "hello", "Tag: x", &[]),
        YAML.replace("Hallo ", "\"Tag: x\" ")
    );
    assert_eq!(
        set(Yaml, YAML, "quoted", "a'b", &[]),
        YAML.replace("'it''s'", "'a''b'")
    );
    assert_eq!(
        set(Yaml, YAML, "empty", "no", &[]),
        YAML.replace("empty:", "empty: \"no\"")
    );
    assert_eq!(
        set(Yaml, YAML, "order.long", "short", &[]),
        YAML.replace("|\n      one\n        two", "short")
    );
    assert_eq!(
        set(
            Yaml,
            YAML,
            "order.open",
            "Offen",
            &["order.long", "order.open"]
        ),
        YAML.replace("        two\n", "        two\n    open: Offen\n")
    );
    assert_eq!(
        set(Yaml, YAML, "a.b", "x", &["a.b", "hello"]),
        YAML.replace("  hello", "  a:\n    b: x\n  hello")
    );
    assert_eq!(set(Yaml, "de:\n", "a.b", "x", &[]), "de:\n  a:\n    b: x\n");
    assert_eq!(set(Yaml, "", "a", "1", &[]), "a: \"1\"\n");
    assert_eq!(
        set(Yaml, "a: 'x'\r\n", "b", "y", &[]),
        "a: 'x'\r\nb: 'y'\r\n"
    );
}

#[test]
fn yaml_loses_and_renames_keys() {
    let own = file(Format::Yaml, YAML);
    assert_eq!(
        own.remove("quoted").expect("there"),
        YAML.replace("  quoted: 'it''s'\n", "")
    );
    assert_eq!(
        own.remove("order.long").expect("there"),
        YAML.replace("    long: |\n      one\n        two\n", "")
    );
    assert_eq!(
        file(Format::Yaml, "a:\n  b: x\nc: y\n")
            .remove("a.b")
            .expect("there"),
        "c: y\n"
    );
    assert_eq!(
        own.rename("order.paid", "order.on"),
        Some(Ok(YAML.replace("paid:", "\"on\":")))
    );
    let moved = own
        .rename("hello", "greet.day")
        .expect("there")
        .expect("moved");
    assert!(
        moved.ends_with("#z\n  greet:\n    day: 'Hallo'\n"),
        "{moved}"
    );
}
