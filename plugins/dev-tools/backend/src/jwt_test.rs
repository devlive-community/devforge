use super::*;

/// A token of `header` and `claims`; made here, so no scanner takes it for a real one.
fn token(header: &str, claims: &str) -> String {
    let coded = |text: &str| URL_SAFE_NO_PAD.encode(text);
    format!("{}.{}.{}", coded(header), coded(claims), coded("signature"))
}

fn open(given: &str) -> Value {
    let now = Timestamp::from_second(1_700_000_000).expect("a time");
    opened(given, &TimeZone::UTC, now).unwrap_or_else(|error| json!(error.code()))
}

#[test]
fn a_token_is_laid_out_with_its_times() {
    let token = token(
        r#"{"alg":"HS256"}"#,
        r#"{"sub":"é","iat":1699999000.5,"exp":1699999999}"#,
    );
    for given in [
        token.clone(),
        format!("Bearer {token}"),
        format!("bearer  {token}\n"),
    ] {
        let answer = open(&given);
        assert_eq!(answer["algorithm"], "HS256");
        assert_eq!(answer["state"], "expired");
        assert!(
            answer["payload"]
                .as_str()
                .expect("a payload")
                .contains("\"sub\": \"é\"")
        );
        assert_eq!(
            answer["times"][0],
            json!({ "id": "iat", "value": "2023-11-14 21:56:40 +00:00" })
        );
        assert_eq!(answer["times"][1]["id"], "exp");
    }
}

#[test]
fn whether_it_counts_now_is_told() {
    let state = |claims: &str| open(&token("{}", claims))["state"].clone();
    assert_eq!(state(r#"{"exp":1700000001}"#), "current");
    assert_eq!(state(r#"{"nbf":1700000001,"exp":1700000002}"#), "early");
    assert_eq!(state(r#"{"exp":"tomorrow"}"#), "endless");
    assert_eq!(state(r#"{"exp":1e300}"#), "endless");
}

#[test]
fn an_encrypted_token_shows_its_header_and_others_are_refused() {
    let header = URL_SAFE_NO_PAD.encode(r#"{"alg":"dir"}"#);
    let answer = open(&format!("{header}..a.b.c"));
    assert_eq!(
        (&answer["state"], &answer["payload"]),
        (&json!("encrypted"), &Value::Null)
    );
    for wrong in [
        "",
        "abc",
        "a.b.c",
        "é.é.é",
        &header,
        &format!("{header}.W10.x"),
    ] {
        assert_eq!(open(wrong), "tools.jwt-invalid", "{wrong}");
    }
}
