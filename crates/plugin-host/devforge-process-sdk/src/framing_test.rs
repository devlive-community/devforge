use std::io::Cursor;

use super::{MAX_FRAME_BYTES, read_frame, write_frame};

fn read_all(bytes: &[u8]) -> Vec<Result<Option<Vec<u8>>, String>> {
    let mut reader = Cursor::new(bytes.to_vec());
    let mut out = Vec::new();
    loop {
        match read_frame(&mut reader) {
            Ok(Some(body)) => out.push(Ok(Some(body))),
            Ok(None) => {
                out.push(Ok(None));
                return out;
            }
            Err(error) => {
                out.push(Err(error.code().to_string()));
                return out;
            }
        }
    }
}

#[test]
fn round_trips_frames() {
    let mut bytes = Vec::new();
    write_frame(&mut bytes, b"{\"a\":1}").expect("write");
    write_frame(&mut bytes, b"").expect("write empty");
    write_frame(&mut bytes, "ünï".as_bytes()).expect("write utf8");
    assert!(bytes.starts_with(b"Content-Length: 7\r\n\r\n{\"a\":1}"));
    assert_eq!(
        read_all(&bytes),
        [
            Ok(Some(b"{\"a\":1}".to_vec())),
            Ok(Some(Vec::new())),
            Ok(Some("ünï".as_bytes().to_vec())),
            Ok(None),
        ]
    );
}

#[test]
fn accepts_other_headers_in_any_case() {
    let bytes = b"content-type: application/json\r\nCONTENT-LENGTH:  2 \r\n\r\nhi";
    assert_eq!(read_all(bytes), [Ok(Some(b"hi".to_vec())), Ok(None)]);
}

#[test]
fn rejects_broken_frames() {
    let code = |bytes: &[u8]| {
        read_all(bytes)
            .into_iter()
            .find_map(Result::err)
            .expect("an error")
    };
    assert_eq!(
        code(b"Content-Length: 5\r\n\r\nab"),
        "process.frame.truncated"
    );
    assert_eq!(code(b"Content-Length: 5\r\n"), "process.frame.truncated");
    assert_eq!(code(b"Content-Length"), "process.frame.truncated");
    assert_eq!(code(b"X: y\r\n\r\n"), "process.frame.malformed");
    assert_eq!(
        code(b"Content-Length: x\r\n\r\n"),
        "process.frame.malformed"
    );
    assert_eq!(code(b"no colon\r\n\r\n"), "process.frame.malformed");
    assert_eq!(code(b"Content-Length: 1\n\n"), "process.frame.malformed");
    let long = format!("X-Pad: {}\r\n", "a".repeat(2000));
    assert_eq!(code(long.as_bytes()), "process.frame.malformed");
    let huge = format!("Content-Length: {}\r\n\r\n", MAX_FRAME_BYTES + 1);
    assert_eq!(code(huge.as_bytes()), "process.frame.too-large");
}
