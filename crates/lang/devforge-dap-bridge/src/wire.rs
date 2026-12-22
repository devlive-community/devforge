//! The protocol's wire: JSON messages, each after a `Content-Length` header, as the Language
//! Server Protocol frames them; but requests, responses and events of the debug protocol's own
//! shape (`seq`, `type`, `command` / `event`).

use std::io::{BufRead, ErrorKind, Read, Write};

use devforge_base::{Error, Result};
use serde_json::{Value, json};

/// Header lines longer than this are not headers.
const MAX_HEADER_LINE: usize = 1024;
/// The largest message read.
pub const MAX_MESSAGE_BYTES: usize = 256 * 1024 * 1024;

fn malformed(reason: &str) -> Error {
    Error::new("dap.wire.malformed").with("reason", reason)
}

/// The next message; `None` at the end of the stream between messages. An adapter that ends may
/// reset its connection instead of closing it: between messages that is the end too.
pub fn read_message(reader: &mut impl BufRead) -> Result<Option<Value>> {
    let mut length = None;
    let mut first = true;
    loop {
        let mut line = Vec::new();
        let read = reader
            .by_ref()
            .take(MAX_HEADER_LINE as u64)
            .read_until(b'\n', &mut line);
        match read {
            Ok(_) => {}
            Err(e) if first && line.is_empty() && e.kind() == ErrorKind::ConnectionReset => {
                return Ok(None);
            }
            Err(e) => return Err(Error::new("dap.wire.io").with("reason", e.to_string())),
        }
        if line.is_empty() {
            return if first {
                Ok(None)
            } else {
                Err(malformed("truncated"))
            };
        }
        first = false;
        let text = String::from_utf8_lossy(&line);
        let text = text.trim_end_matches(['\r', '\n']);
        if text.is_empty() {
            break;
        }
        let (name, value) = text
            .split_once(':')
            .ok_or_else(|| malformed("header-without-colon"))?;
        if name.trim().eq_ignore_ascii_case("content-length") {
            length = Some(
                value
                    .trim()
                    .parse::<usize>()
                    .map_err(|_| malformed("bad-content-length"))?,
            );
        }
    }
    let length = length.ok_or_else(|| malformed("missing-content-length"))?;
    if length > MAX_MESSAGE_BYTES {
        return Err(malformed("too-large"));
    }
    let mut body = vec![0; length];
    reader
        .read_exact(&mut body)
        .map_err(|_| malformed("truncated"))?;
    serde_json::from_slice(&body)
        .map(Some)
        .map_err(|e| malformed("not-json").with("detail", e.to_string()))
}

/// Writes `message` with its header.
pub fn write_message(writer: &mut impl Write, message: &Value) -> Result<()> {
    let body = message.to_string();
    let io = |e: std::io::Error| Error::new("dap.wire.io").with("reason", e.to_string());
    write!(writer, "Content-Length: {}\r\n\r\n", body.len()).map_err(io)?;
    writer.write_all(body.as_bytes()).map_err(io)?;
    writer.flush().map_err(io)
}

pub fn request(seq: i64, command: &str, arguments: Value) -> Value {
    let mut message = json!({ "seq": seq, "type": "request", "command": command });
    if !arguments.is_null() {
        message["arguments"] = arguments;
    }
    message
}

/// The answer to the adapter's request `request_seq`: a body, or a failure's message.
pub fn response(
    seq: i64,
    request_seq: i64,
    command: &str,
    outcome: std::result::Result<Value, String>,
) -> Value {
    match outcome {
        Ok(body) => json!({
            "seq": seq,
            "type": "response",
            "request_seq": request_seq,
            "command": command,
            "success": true,
            "body": body,
        }),
        Err(message) => json!({
            "seq": seq,
            "type": "response",
            "request_seq": request_seq,
            "command": command,
            "success": false,
            "message": message,
        }),
    }
}

#[cfg(test)]
#[path = "wire_test.rs"]
mod tests;
