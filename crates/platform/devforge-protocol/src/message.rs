//! Message model and JSON codec.

use devforge_base::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Request id, unique per direction within a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(transparent)]
pub struct RequestId(pub u64);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", tag = "type")]
pub enum Message {
    Request {
        id: RequestId,
        method: String,
        #[serde(default)]
        #[cfg_attr(feature = "ts", ts(type = "unknown"))]
        params: Value,
    },
    /// Exactly one of `result` and `error` is meaningful; `error` wins when present.
    Response {
        id: RequestId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional, type = "unknown"))]
        result: Option<Value>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional, type = "DfpError"))]
        error: Option<Error>,
    },
    Notification {
        method: String,
        #[serde(default)]
        #[cfg_attr(feature = "ts", ts(type = "unknown"))]
        params: Value,
    },
    /// A chunk of a streamed response to request `id`; `seq` starts at 0.
    Stream {
        id: RequestId,
        seq: u64,
        #[cfg_attr(feature = "ts", ts(type = "unknown"))]
        chunk: Value,
        #[serde(default)]
        done: bool,
    },
    /// Asks the other side to stop working on request `id`; it answers with a
    /// `cancelled` error.
    Cancel { id: RequestId },
}

impl Message {
    pub fn request(id: u64, method: &str, params: Value) -> Self {
        Self::Request {
            id: RequestId(id),
            method: method.to_string(),
            params,
        }
    }

    pub fn notification(method: &str, params: Value) -> Self {
        Self::Notification {
            method: method.to_string(),
            params,
        }
    }

    pub fn ok(id: RequestId, result: Value) -> Self {
        Self::Response {
            id,
            result: Some(result),
            error: None,
        }
    }

    pub fn err(id: RequestId, error: Error) -> Self {
        Self::Response {
            id,
            result: None,
            error: Some(error),
        }
    }

    /// Turns a response into the handler outcome it carries.
    pub fn into_outcome(self) -> Option<(RequestId, Result<Value>)> {
        match self {
            Self::Response {
                id,
                error: Some(error),
                ..
            } => Some((id, Err(error))),
            Self::Response { id, result, .. } => Some((id, Ok(result.unwrap_or(Value::Null)))),
            _ => None,
        }
    }
}

/// `namespace/method`, each part starting with a letter and made of letters, digits, `-`
/// and `.`, e.g. `plugins/install` or `java.debug/evaluate`.
pub fn validate_method(method: &str) -> Result<()> {
    let part_ok = |part: &str| {
        part.starts_with(|c: char| c.is_ascii_alphabetic())
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.'))
    };
    match method.split_once('/') {
        Some((namespace, name)) if part_ok(namespace) && part_ok(name) => Ok(()),
        _ => Err(Error::new("protocol.method.invalid").with("method", method)),
    }
}

pub fn encode(message: &Message) -> Result<String> {
    serde_json::to_string(message)
        .map_err(|err| Error::new("protocol.encode-failed").with("reason", err.to_string()))
}

/// Parses one message and checks method names.
pub fn decode(text: &str) -> Result<Message> {
    let message: Message = serde_json::from_str(text)
        .map_err(|err| Error::new("protocol.malformed").with("reason", err.to_string()))?;
    if let Message::Request { method, .. } | Message::Notification { method, .. } = &message {
        validate_method(method)?;
    }
    Ok(message)
}

#[cfg(test)]
#[path = "message_test.rs"]
mod tests;
