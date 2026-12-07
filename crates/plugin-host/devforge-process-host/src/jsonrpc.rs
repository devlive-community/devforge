//! JSON-RPC 2.0 messages and their mapping to platform errors.

use std::collections::BTreeMap;

use devforge_base::{Error, ParamValue, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// A request id. The host sends numbers; plugins may also use strings.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RpcId {
    Number(i64),
    Text(String),
}

/// A JSON-RPC error object.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl RpcError {
    pub const PARSE_ERROR: i64 = -32700;
    pub const INVALID_REQUEST: i64 = -32600;
    pub const METHOD_NOT_FOUND: i64 = -32601;
    /// Platform errors carried in `data`.
    pub const APPLICATION: i64 = -32000;
    /// The request was cancelled.
    pub const CANCELLED: i64 = -32800;

    /// A platform error for the wire: `message` is the code, `data` holds code and params.
    pub fn from_error(error: &Error) -> Self {
        Self {
            code: if error.is_cancelled() {
                Self::CANCELLED
            } else {
                Self::APPLICATION
            },
            message: error.code().to_string(),
            data: Some(json!({ "code": error.code(), "params": error.params() })),
        }
    }

    /// The platform error this carries. Errors without a valid platform code become
    /// `process.rpc.error` with the JSON-RPC code and message.
    pub fn into_error(self) -> Error {
        #[derive(Deserialize)]
        struct Data {
            code: String,
            #[serde(default)]
            params: BTreeMap<String, ParamValue>,
        }
        let carried = self
            .data
            .clone()
            .and_then(|data| serde_json::from_value::<Data>(data).ok())
            .and_then(|data| {
                let base = Error::dynamic(data.code)?;
                Some(
                    data.params
                        .into_iter()
                        .fold(base, |error, (name, value)| error.with(name, value)),
                )
            });
        match carried {
            Some(error) => error,
            None if self.code == Self::CANCELLED => Error::cancelled(),
            None if self.code == Self::METHOD_NOT_FOUND => {
                Error::new("process.rpc.method-not-found").with("message", self.message)
            }
            None => Error::new("process.rpc.error")
                .with("rpc-code", self.code)
                .with("message", self.message),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum RpcMessage {
    Request {
        id: RpcId,
        method: String,
        params: Value,
    },
    Notification {
        method: String,
        params: Value,
    },
    /// `id` is `None` when the peer could not tell which request failed (e.g. a parse error).
    Response {
        id: Option<RpcId>,
        outcome: std::result::Result<Value, RpcError>,
    },
}

fn invalid(reason: &str) -> Error {
    Error::new("process.rpc.invalid").with("reason", reason)
}

impl RpcMessage {
    pub fn request(id: i64, method: &str, params: Value) -> Self {
        Self::Request {
            id: RpcId::Number(id),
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

    /// A response carrying a handler's outcome.
    pub fn response(id: RpcId, outcome: Result<Value>) -> Self {
        Self::Response {
            id: Some(id),
            outcome: outcome.map_err(|error| RpcError::from_error(&error)),
        }
    }

    pub fn to_json(&self) -> Value {
        let mut object = Map::new();
        object.insert("jsonrpc".into(), json!("2.0"));
        match self {
            Self::Request { id, method, params } => {
                object.insert("id".into(), json!(id));
                object.insert("method".into(), json!(method));
                object.insert("params".into(), params.clone());
            }
            Self::Notification { method, params } => {
                object.insert("method".into(), json!(method));
                object.insert("params".into(), params.clone());
            }
            Self::Response { id, outcome } => {
                object.insert("id".into(), json!(id));
                match outcome {
                    Ok(result) => object.insert("result".into(), result.clone()),
                    Err(error) => object.insert("error".into(), json!(error)),
                };
            }
        }
        Value::Object(object)
    }

    pub fn encode(&self) -> Vec<u8> {
        self.to_json().to_string().into_bytes()
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let value: Value = serde_json::from_slice(bytes)
            .map_err(|e| Error::new("process.rpc.parse-error").with("reason", e.to_string()))?;
        Self::from_json(value)
    }

    pub fn from_json(value: Value) -> Result<Self> {
        let Value::Object(mut object) = value else {
            return Err(invalid("not-an-object"));
        };
        if object.get("jsonrpc") != Some(&json!("2.0")) {
            return Err(invalid("version"));
        }
        let id = match object.remove("id") {
            None => None,
            Some(Value::Null) => Some(None),
            Some(id) => Some(Some(
                serde_json::from_value::<RpcId>(id).map_err(|_| invalid("id"))?,
            )),
        };
        let params = object.remove("params").unwrap_or(Value::Null);
        if let Some(method) = object.remove("method") {
            let Value::String(method) = method else {
                return Err(invalid("method"));
            };
            return Ok(match id {
                None => Self::Notification { method, params },
                Some(Some(id)) => Self::Request { id, method, params },
                Some(None) => return Err(invalid("null-request-id")),
            });
        }
        let id = id.ok_or_else(|| invalid("no-method-or-id"))?;
        let outcome =
            match (object.remove("result"), object.remove("error")) {
                (_, Some(error)) => Err(serde_json::from_value::<RpcError>(error)
                    .map_err(|_| invalid("error-object"))?),
                (Some(result), None) => Ok(result),
                (None, None) => return Err(invalid("no-result-or-error")),
            };
        Ok(Self::Response { id, outcome })
    }
}

#[cfg(test)]
#[path = "jsonrpc_test.rs"]
mod tests;
