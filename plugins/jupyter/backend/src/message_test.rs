use super::*;

#[test]
fn signatures_are_those_of_the_standard() {
    // RFC 4231, cases 2 and 6.
    let signed = sign(b"Jefe", &[b"what do ya want ", b"for nothing?"]);
    assert_eq!(
        signed,
        "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
    );
    let text = b"Test Using Larger Than Block-Size Key - Hash Key First";
    let signed = sign(&[0xaa; 131], &[text]);
    assert_eq!(
        signed,
        "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54"
    );
}

#[test]
fn only_messages_signed_with_the_key_are_read() {
    let content = json!({ "code": "é = 1" });
    let mut frames = encode("key", "s", "one", "execute_request", &content);
    frames.insert(0, b"topic".to_vec());
    let message = decode("key", &frames).expect("a message");
    assert_eq!(
        (message.kind.as_str(), message.id.as_str()),
        ("execute_request", "one")
    );
    assert_eq!((message.parent.as_str(), message.content), ("", content));
    assert_eq!(decode("other", &frames), None);
    assert_eq!(decode("key", &frames[..4]), None);
    assert_ne!(random(16), random(16));
}
