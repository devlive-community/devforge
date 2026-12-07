use super::{KeyPair, PublicKey, hex, unhex};

#[test]
fn keys_round_trip_through_hex() {
    let key = KeyPair::generate().expect("generate");
    let again = KeyPair::from_secret_hex(&key.to_secret_hex()).expect("secret");
    assert_eq!(again.public(), key.public());
    let public = PublicKey::from_hex(&key.public().to_hex()).expect("public");
    assert_eq!(public, key.public());
    assert_ne!(KeyPair::generate().expect("other").public(), key.public());
    // The secret never shows in debug output.
    assert!(!format!("{key:?}").contains(&key.to_secret_hex()));
}

#[test]
fn rejects_malformed_hex() {
    for bad in ["", "abc", &"g".repeat(64), &"A".repeat(64), &"0".repeat(66)] {
        assert_eq!(
            KeyPair::from_secret_hex(bad).expect_err(bad).code(),
            "plugin.sign.key-malformed"
        );
        assert!(PublicKey::from_hex(bad).is_err(), "{bad}");
    }
    assert_eq!(unhex::<2>("0aff"), Some([0x0a, 0xff]));
    assert_eq!(hex(&[0x0a, 0xff]), "0aff");
}

#[test]
fn signatures_verify_only_for_their_message() {
    let key = KeyPair::from_seed(&[7; 32]);
    let signature = key.sign(b"hello");
    assert!(key.public().verify(b"hello", &signature));
    assert!(!key.public().verify(b"hullo", &signature));
    assert!(
        !KeyPair::from_seed(&[8; 32])
            .public()
            .verify(b"hello", &signature)
    );
}
