use std::io::Cursor;

use serde_json::json;

use super::{read_message, request, response, write_message};

#[test]
fn messages_round_trip() {
    let mut bytes = Vec::new();
    write_message(&mut bytes, &request(1, "threads", serde_json::Value::Null)).expect("write");
    write_message(&mut bytes, &response(2, 7, "evaluate", Err("nope".into()))).expect("write");
    let mut reader = Cursor::new(bytes);
    let first = read_message(&mut reader).expect("read").expect("first");
    assert_eq!(
        first,
        json!({ "seq": 1, "type": "request", "command": "threads" })
    );
    let second = read_message(&mut reader).expect("read").expect("second");
    assert_eq!(second["success"], false);
    assert_eq!(second["request_seq"], 7);
    assert!(read_message(&mut reader).expect("end").is_none());
}

#[test]
fn broken_frames_are_errors() {
    let mut reader = Cursor::new(b"Content-Length: 10\r\n\r\n{}".to_vec());
    assert_eq!(
        read_message(&mut reader).expect_err("truncated").code(),
        "dap.wire.malformed"
    );
    let mut reader = Cursor::new(b"Content-Length: 2\r\n\r\nno".to_vec());
    let error = read_message(&mut reader).expect_err("not json");
    assert!(error.params().contains_key("detail"));
}
