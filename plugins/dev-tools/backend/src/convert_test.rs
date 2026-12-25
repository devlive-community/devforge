use super::*;

fn zone() -> TimeZone {
    TimeZone::fixed(jiff::tz::offset(8))
}

fn one(how: &str, given: &str) -> String {
    let answer = convert(how, given, &zone()).unwrap_or_else(|e| json!({ "text": e.code() }));
    answer["text"].as_str().expect("a text").to_string()
}

fn row(how: &str, given: &str, id: &str) -> String {
    let answer = convert(how, given, &zone()).expect(given);
    let rows = answer["rows"].as_array().expect("rows");
    let row = rows.iter().find(|row| row["id"] == id).expect(id);
    row["value"].as_str().expect("a value").to_string()
}

#[test]
fn encodings_go_both_ways() {
    let text = "a b/ü+\"中😀\\\n";
    for kind in ["base64", "url", "java"] {
        let (to, from) = match kind {
            "java" => ("java-escape".to_string(), "java-unescape".to_string()),
            kind => (format!("{kind}-encode"), format!("{kind}-decode")),
        };
        assert_eq!(one(&from, &one(&to, text)), text, "{kind}");
    }
    assert_eq!(one("java-escape", "中\"😀"), "\\u4e2d\\\"\\ud83d\\ude00");
    assert_eq!(one("base64-decode", "_-8\n"), "tools.not-text");
    assert_eq!(one("base64-decode", "a?"), "tools.base64-invalid");
    assert_eq!(one("url-decode", "a+b%2"), "tools.url-invalid");
    assert_eq!(one("url-decode", "a+b%20c"), "a b c");
    assert_eq!(one("java-unescape", "\\x"), "tools.escape-invalid");
}

#[test]
fn times_are_read_in_many_ways() {
    for given in [
        "1700000000",
        "1700000000000",
        "2023-11-14T22:13:20Z",
        "2023-11-15 06:13:20",
        "2023/11/15 06:13:20",
        "2023-11-15T06:13:20+08:00",
    ] {
        assert_eq!(row("time", given, "seconds"), "1700000000", "{given}");
        assert_eq!(
            row("time", given, "local"),
            "2023-11-15 06:13:20 +08:00",
            "{given}"
        );
        assert_eq!(
            row("time", given, "utc"),
            "2023-11-14 22:13:20 +00:00",
            "{given}"
        );
    }
    assert_eq!(
        row("time", "2023-11-15", "local"),
        "2023-11-15 00:00:00 +08:00"
    );
    assert_eq!(
        row("time", "1700000000123", "local"),
        "2023-11-15 06:13:20.123 +08:00"
    );
    assert_eq!(one("time", "soon"), "tools.time-invalid");
}

#[test]
fn hashes_names_and_numbers() {
    assert_eq!(
        row("hash", "abc", "md5"),
        "900150983cd24fb0d6963f7d28e17f72"
    );
    assert_eq!(
        row("hash", "abc", "sha1"),
        "a9993e364706816aba3e25717850c26c9cd0d89d"
    );
    assert!(row("hash", "abc", "sha256").starts_with("ba7816bf8f01cfea"));
    for given in [
        "userHTTPName",
        "user_http_name",
        "USER-HTTP-NAME",
        "User Http Name",
    ] {
        assert_eq!(row("case", given, "camel"), "userHttpName", "{given}");
        assert_eq!(row("case", given, "constant"), "USER_HTTP_NAME", "{given}");
    }
    assert_eq!(row("number", "0xFF", "decimal"), "255");
    assert_eq!(row("number", "-1_000", "hexadecimal"), "-0x3E8");
    for wrong in ["", "12a", "--1", "0x"] {
        assert_eq!(one("number", wrong), "tools.number-invalid", "{wrong}");
    }
}
