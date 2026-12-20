use super::Revocations;
use crate::key::KeyPair;
use crate::signature::{TrustStore, sign_author, verify_package};

#[test]
fn revoked_versions_and_keys_are_refused() {
    let author = KeyPair::from_seed(&[5; 32]);
    let text = format!(
        r#"{{"schema": 1,
            "plugins": [{{"id": "org.example.tool", "versions": ["1.2.0"], "reason": "malware"}},
                        {{"id": "org.example.old", "versions": ["*"], "reason": "abandoned"}}],
            "keys": [{{"key": "{}", "reason": "key-compromised"}}, {{"key": "nonsense", "reason": "x"}}]}}"#,
        author.public().to_hex()
    );
    let revocations = Revocations::parse(text.as_bytes()).expect("parse");
    assert_eq!(
        revocations
            .plugin("org.example.tool", "1.2.0")
            .map(|r| r.reason.as_str()),
        Some("malware")
    );
    assert!(revocations.plugin("org.example.tool", "1.2.1").is_none());
    assert!(revocations.plugin("org.example.old", "0.1.0").is_some());

    let digests = b"digests";
    let signature = sign_author(&author, digests);
    let mut trust = TrustStore::new();
    verify_package(digests, Some(&signature), None, &trust).expect("before");
    revocations.apply(&mut trust);
    assert_eq!(
        verify_package(digests, Some(&signature), None, &trust)
            .expect_err("revoked")
            .code(),
        "plugin.sign.key-revoked"
    );

    assert_eq!(
        Revocations::parse(br#"{"schema": 2}"#)
            .expect_err("schema")
            .code(),
        "tuf.revocations-malformed"
    );
    assert_eq!(
        Revocations::parse(br#"{"schema": 1}"#).expect("empty"),
        Revocations::default()
    );
}
