//! The `jdt` file system: what JDT LS names a library's class by (`jdt://contents/...`), shown
//! as Java source. The IDE keeps such a place as `jdt:///<the URI encoded>/<Name>.java`; a read
//! asks the server for the class's content (`java/classFileContents`): its attached source, or
//! what the server tells of it.

use std::time::Duration;

use devforge_base::{Error, Result};
use devforge_process_sdk::Host;
use serde_json::{Value, json};

use crate::SERVER;

/// The implementation the `jdt` file system names.
pub const IMPLEMENTATION: &str = "classfile";
/// How long the server may take to give a class's content.
const TIMEOUT: Duration = Duration::from_secs(60);

fn hex(digit: u8) -> Option<u8> {
    match digit {
        b'0'..=b'9' => Some(digit - b'0'),
        b'a'..=b'f' => Some(digit - b'a' + 10),
        b'A'..=b'F' => Some(digit - b'A' + 10),
        _ => None,
    }
}

/// The server's URI a `jdt:///...` path keeps in its first segment.
pub fn uri_of(path: &str) -> Option<String> {
    let rest = path.strip_prefix("jdt:///")?;
    let raw = rest.split('/').next()?.as_bytes();
    let mut bytes = Vec::with_capacity(raw.len());
    let mut at = 0;
    while at < raw.len() {
        if raw[at] == b'%' {
            bytes.push(hex(*raw.get(at + 1)?)? * 16 + hex(*raw.get(at + 2)?)?);
            at += 3;
        } else {
            bytes.push(raw[at]);
            at += 1;
        }
    }
    String::from_utf8(bytes)
        .ok()
        .filter(|uri| uri.starts_with("jdt://"))
}

/// The text of the class at `path` (`{path}` → `{text}`).
pub fn read(host: &Host, args: &Value) -> Result<Value> {
    let path = args["path"].as_str().unwrap_or_default();
    let uri = uri_of(path).ok_or_else(|| Error::new("jdt.classfile-invalid").with("path", path))?;
    let answer = host.request_within(
        TIMEOUT,
        "language/request",
        json!({
            "server": SERVER,
            "method": "java/classFileContents",
            "params": { "uri": uri },
        }),
    )?;
    match answer.as_str() {
        Some(text) if !text.is_empty() => Ok(json!({ "text": text })),
        _ => Err(Error::new("jdt.classfile-unavailable").with("path", path)),
    }
}

#[cfg(test)]
#[path = "classfile_test.rs"]
mod tests;
