//! `Content-Length` framing over byte streams.

use std::io::{BufRead, ErrorKind, Read, Write};

use devforge_base::{Error, Result};

/// Largest body accepted or sent.
pub const MAX_FRAME_BYTES: usize = 64 << 20;

/// Longest header line, terminator included.
const MAX_HEADER_LINE: usize = 1024;

fn io_error(error: &std::io::Error) -> Error {
    Error::new("process.io").with("reason", error.to_string())
}

fn malformed(reason: &str) -> Error {
    Error::new("process.frame.malformed").with("reason", reason)
}

/// Reads the next frame body. `Ok(None)` means the stream ended cleanly between frames.
pub fn read_frame(reader: &mut impl BufRead) -> Result<Option<Vec<u8>>> {
    let mut length = None;
    let mut first = true;
    loop {
        let mut line = Vec::new();
        reader
            .by_ref()
            .take(MAX_HEADER_LINE as u64)
            .read_until(b'\n', &mut line)
            .map_err(|e| io_error(&e))?;
        if line.is_empty() {
            return if first {
                Ok(None)
            } else {
                Err(Error::new("process.frame.truncated"))
            };
        }
        first = false;
        let Some(line) = line.strip_suffix(b"\r\n") else {
            return Err(if line.len() >= MAX_HEADER_LINE {
                malformed("header-too-long")
            } else if line.ends_with(b"\n") {
                malformed("bare-newline")
            } else {
                Error::new("process.frame.truncated")
            });
        };
        if line.is_empty() {
            break;
        }
        let line = std::str::from_utf8(line).map_err(|_| malformed("header-not-utf8"))?;
        let (name, value) = line
            .split_once(':')
            .ok_or_else(|| malformed("header-without-colon"))?;
        if name.trim().eq_ignore_ascii_case("content-length") {
            let value: usize = value
                .trim()
                .parse()
                .map_err(|_| malformed("bad-content-length"))?;
            length = Some(value);
        }
    }
    let length = length.ok_or_else(|| malformed("missing-content-length"))?;
    if length > MAX_FRAME_BYTES {
        return Err(Error::new("process.frame.too-large")
            .with("bytes", length)
            .with("limit", MAX_FRAME_BYTES));
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).map_err(|e| {
        if e.kind() == ErrorKind::UnexpectedEof {
            Error::new("process.frame.truncated")
        } else {
            io_error(&e)
        }
    })?;
    Ok(Some(body))
}

/// Writes one frame and flushes.
pub fn write_frame(writer: &mut impl Write, body: &[u8]) -> Result<()> {
    if body.len() > MAX_FRAME_BYTES {
        return Err(Error::new("process.frame.too-large")
            .with("bytes", body.len())
            .with("limit", MAX_FRAME_BYTES));
    }
    let header = format!("Content-Length: {}\r\n\r\n", body.len());
    writer
        .write_all(header.as_bytes())
        .and_then(|()| writer.write_all(body))
        .and_then(|()| writer.flush())
        .map_err(|e| io_error(&e))
}

#[cfg(test)]
#[path = "framing_test.rs"]
mod tests;
