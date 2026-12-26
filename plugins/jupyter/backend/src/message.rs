//! A kernel's messages: a header, that of the message they answer, and a content, all in JSON
//! and signed with the key both sides know.

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const DELIMITER: &[u8] = b"<IDS|MSG>";
/// The size of the blocks SHA-256 works on.
const BLOCK: usize = 64;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Message {
    pub kind: String,
    pub id: String,
    /// The id of the message this one answers.
    pub parent: String,
    pub content: Value,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// `size` random bytes, in hexadecimal.
pub fn random(size: usize) -> String {
    let mut bytes = vec![0; size];
    // Without the system's randomness nothing here would be safe.
    getrandom::fill(&mut bytes).expect("the system's random numbers");
    hex(&bytes)
}

/// HMAC-SHA256 of `parts`, one after the other.
pub(crate) fn sign(key: &[u8], parts: &[&[u8]]) -> String {
    let mut block = [0; BLOCK];
    if key.len() > BLOCK {
        block[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let mut inner = Sha256::new();
    inner.update(block.map(|byte| byte ^ 0x36));
    for part in parts {
        inner.update(part);
    }
    let mut outer = Sha256::new();
    outer.update(block.map(|byte| byte ^ 0x5c));
    outer.update(inner.finalize());
    hex(&outer.finalize())
}

/// The frames of a message `kind`, whose id is `id`.
pub fn encode(key: &str, session: &str, id: &str, kind: &str, content: &Value) -> Vec<Vec<u8>> {
    let header = json!({
        "msg_id": id, "msg_type": kind, "session": session, "username": "devforge",
        "version": "5.3", "date": "2000-01-01T00:00:00.000000Z",
    });
    let bodies = [&header, &json!({}), &json!({}), content].map(|v| v.to_string().into_bytes());
    let signature = sign(key.as_bytes(), &bodies.each_ref().map(Vec::as_slice));
    let mut frames = vec![DELIMITER.to_vec(), signature.into_bytes()];
    frames.extend(bodies);
    frames
}

/// The message in `frames`; none for one that is not signed with `key`.
pub fn decode(key: &str, frames: &[Vec<u8>]) -> Option<Message> {
    let start = frames.iter().position(|frame| frame == DELIMITER)?;
    let [signature, header, parent, metadata, content, ..] = &frames[start + 1..] else {
        return None;
    };
    let signed = sign(key.as_bytes(), &[header, parent, metadata, content]);
    if signed.as_bytes() != signature.as_slice() {
        return None;
    }
    let header: Value = serde_json::from_slice(header).ok()?;
    let parent: Value = serde_json::from_slice(parent).ok()?;
    let text = |value: &Value| value.as_str().unwrap_or_default().to_string();
    Some(Message {
        kind: text(&header["msg_type"]),
        id: text(&header["msg_id"]),
        parent: text(&parent["msg_id"]),
        content: serde_json::from_slice(content).ok()?,
    })
}

#[cfg(test)]
#[path = "message_test.rs"]
mod tests;
