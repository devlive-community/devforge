use std::io::Cursor;

use serde_json::json;

use super::{notification, read_message, response, write_message};

#[test]
fn messages_survive_the_wire() {
    let mut bytes = Vec::new();
    write_message(&mut bytes, &notification("a/b", json!({ "x": "é" }))).expect("write");
    write_message(&mut bytes, &response(json!(3), Err((-32601, "no".into())))).expect("write");
    let mut reader = Cursor::new(bytes);
    let first = read_message(&mut reader).expect("read").expect("message");
    assert_eq!(first["params"]["x"], "é");
    let second = read_message(&mut reader).expect("read").expect("message");
    assert_eq!(second["error"]["code"], -32601);
    assert_eq!(read_message(&mut reader).expect("end"), None);
}

#[test]
fn other_headers_are_ignored_and_bad_frames_refused() {
    let text = "Content-Type: application/json\r\ncontent-length: 2\r\n\r\n{}";
    let read = read_message(&mut Cursor::new(text)).expect("read");
    assert_eq!(read, Some(json!({})));
    for bad in [
        "X: 1\r\n\r\n{}",
        "Content-Length: 9\r\n\r\n{}",
        "nonsense\r\n\r\n",
        "Content-Length: 2\r\n",
    ] {
        let error = read_message(&mut Cursor::new(bad)).expect_err(bad);
        assert_eq!(error.code(), "lsp.wire.malformed", "{bad}");
    }
}
