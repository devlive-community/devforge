use std::io::{BufReader, Cursor, ErrorKind, Read};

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

/// A connection that gives some bytes and is then reset.
struct Reset(Cursor<Vec<u8>>);

impl Read for Reset {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self.0.read(buf)? {
            0 => Err(ErrorKind::ConnectionReset.into()),
            read => Ok(read),
        }
    }
}

#[test]
fn a_connection_reset_between_messages_is_the_end() {
    let mut bytes = Vec::new();
    write_message(&mut bytes, &request(1, "threads", serde_json::Value::Null)).expect("write");
    let mut reader = BufReader::new(Reset(Cursor::new(bytes)));
    assert!(read_message(&mut reader).expect("read").is_some());
    assert!(read_message(&mut reader).expect("end").is_none());

    let mut reader = BufReader::new(Reset(Cursor::new(b"Content-Length: 10\r\n".to_vec())));
    assert_eq!(
        read_message(&mut reader).expect_err("cut").code(),
        "dap.wire.io"
    );
}
