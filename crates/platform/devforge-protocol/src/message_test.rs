use devforge_base::Error;
use serde_json::json;

use super::{Message, RequestId, decode, encode, validate_method};

#[test]
fn round_trips_every_message_kind() {
    let messages = [
        Message::request(
            1,
            "plugins/install",
            json!({ "id": "org.devlive.devforge.maven" }),
        ),
        Message::ok(RequestId(1), json!({ "restartRequired": false })),
        Message::err(
            RequestId(2),
            Error::new("plugins.not-found").with("id", "x"),
        ),
        Message::notification("editor/didChange", json!({ "docId": 3, "version": 7 })),
        Message::Stream {
            id: RequestId(4),
            seq: 0,
            chunk: json!(["a", "b"]),
            done: true,
        },
        Message::Cancel { id: RequestId(4) },
    ];
    for message in messages {
        let text = encode(&message).expect("encode");
        assert_eq!(decode(&text).expect("decode"), message, "{text}");
    }
}

#[test]
fn uses_a_stable_wire_shape() {
    let text = encode(&Message::request(9, "index/status", json!(null))).expect("encode");
    assert_eq!(
        text,
        r#"{"type":"request","id":9,"method":"index/status","params":null}"#
    );
    let error = encode(&Message::err(RequestId(9), Error::new("index.busy"))).expect("encode");
    assert_eq!(
        error,
        r#"{"type":"response","id":9,"error":{"code":"index.busy"}}"#
    );
}

#[test]
fn turns_responses_into_outcomes() {
    let (id, outcome) = Message::ok(RequestId(1), json!(5))
        .into_outcome()
        .expect("response");
    assert_eq!((id, outcome.expect("ok")), (RequestId(1), json!(5)));
    let (_, outcome) = Message::err(RequestId(1), Error::new("x.y"))
        .into_outcome()
        .expect("response");
    assert_eq!(outcome.expect_err("err").code(), "x.y");
    assert!(
        Message::Cancel { id: RequestId(1) }
            .into_outcome()
            .is_none()
    );
}

#[test]
fn rejects_malformed_input_and_bad_methods() {
    assert_eq!(decode("{").expect_err("json").code(), "protocol.malformed");
    assert_eq!(
        decode(r#"{"type":"teleport"}"#).expect_err("type").code(),
        "protocol.malformed"
    );
    assert_eq!(
        decode(r#"{"type":"notification","method":"noSlash"}"#)
            .expect_err("method")
            .code(),
        "protocol.method.invalid"
    );
    for good in ["editor/didChange", "java.debug/evaluate", "a/b-c"] {
        validate_method(good).expect(good);
    }
    for bad in ["", "/x", "x/", "1x/y", "a/b/c", "a/b c"] {
        assert!(validate_method(bad).is_err(), "{bad}");
    }
}
