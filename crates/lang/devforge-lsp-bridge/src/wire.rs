//! The protocol's wire: JSON-RPC 2.0 messages, each after a `Content-Length` header.

use std::io::{BufRead, Read, Write};

use devforge_base::{Error, Result};
use serde_json::{Value, json};

/// Header lines longer than this are not headers.
const MAX_HEADER_LINE: usize = 1024;
/// The largest message read; servers do not send more in one.
pub const MAX_MESSAGE_BYTES: usize = 256 * 1024 * 1024;

fn malformed(reason: &str) -> Error {
    Error::new("lsp.wire.malformed").with("reason", reason)
}

/// The next message; `None` at the end of the stream between messages.
pub fn read_message(reader: &mut impl BufRead) -> Result<Option<Value>> {
    let mut length = None;
    let mut first = true;
    loop {
        let mut line = Vec::new();
        reader
            .by_ref()
            .take(MAX_HEADER_LINE as u64)
            .read_until(b'\n', &mut line)
            .map_err(|e| Error::new("lsp.wire.io").with("reason", e.to_string()))?;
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
    let io = |e: std::io::Error| Error::new("lsp.wire.io").with("reason", e.to_string());
    write!(writer, "Content-Length: {}\r\n\r\n", body.len()).map_err(io)?;
    writer.write_all(body.as_bytes()).map_err(io)?;
    writer.flush().map_err(io)
}

pub fn request(id: i64, method: &str, params: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })
}

pub fn notification(method: &str, params: Value) -> Value {
    json!({ "jsonrpc": "2.0", "method": method, "params": params })
}

/// The answer to request `id`: its result, or an error `{code, message}`.
pub fn response(id: Value, outcome: std::result::Result<Value, (i64, String)>) -> Value {
    match outcome {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err((code, message)) => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": code, "message": message },
        }),
    }
}

#[cfg(test)]
#[path = "wire_test.rs"]
mod tests;
