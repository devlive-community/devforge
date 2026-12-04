//! Session start: version negotiation and capability exchange.
//!
//! The client sends `initialize` with a [`ClientHello`]. Major versions must match; the session
//! runs at the lower minor version of the two sides, and only capabilities both sides list are
//! enabled. Until the handshake completes, any other request is answered with
//! `protocol.not-initialized`.

use std::collections::BTreeSet;
use std::fmt;
use std::str::FromStr;

use devforge_base::{Error, Result};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

use crate::message::{Message, RequestId};

pub const INITIALIZE: &str = "session/initialize";

/// The protocol version this build speaks.
pub const PROTOCOL_VERSION: ProtocolVersion = ProtocolVersion { major: 1, minor: 0 };

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ProtocolVersion {
    pub major: u16,
    pub minor: u16,
}

impl fmt::Display for ProtocolVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

impl FromStr for ProtocolVersion {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self> {
        let invalid = || Error::new("protocol.version.invalid").with("version", text);
        let (major, minor) = text.split_once('.').ok_or_else(invalid)?;
        Ok(Self {
            major: major.parse().map_err(|_| invalid())?,
            minor: minor.parse().map_err(|_| invalid())?,
        })
    }
}

impl Serialize for ProtocolVersion {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for ProtocolVersion {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse()
            .map_err(|_| serde::de::Error::custom("invalid protocol version"))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ClientHello {
    /// `major.minor`, e.g. `1.0`.
    #[cfg_attr(feature = "ts", ts(type = "string"))]
    pub protocol_version: ProtocolVersion,
    pub client_name: String,
    pub client_version: String,
    /// BCP 47 tag, e.g. `zh-CN`.
    pub locale: String,
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<String>>"))]
    pub capabilities: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ServerHello {
    /// `major.minor`, e.g. `1.0`.
    #[cfg_attr(feature = "ts", ts(type = "string"))]
    pub protocol_version: ProtocolVersion,
    pub server_version: String,
    pub session_id: String,
    /// Capabilities enabled for this session (the intersection of both sides).
    #[cfg_attr(feature = "ts", ts(as = "Vec<String>"))]
    pub capabilities: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionState {
    AwaitingHello,
    Ready {
        version: ProtocolVersion,
        capabilities: BTreeSet<String>,
        locale: String,
    },
}

/// The server side of the handshake.
#[derive(Debug)]
pub struct Session {
    id: String,
    server_version: String,
    supported: ProtocolVersion,
    capabilities: BTreeSet<String>,
    state: SessionState,
}

impl Session {
    pub fn new(
        id: &str,
        server_version: &str,
        capabilities: impl IntoIterator<Item = String>,
    ) -> Self {
        Self {
            id: id.to_string(),
            server_version: server_version.to_string(),
            supported: PROTOCOL_VERSION,
            capabilities: capabilities.into_iter().collect(),
            state: SessionState::AwaitingHello,
        }
    }

    pub fn state(&self) -> &SessionState {
        &self.state
    }

    pub fn is_ready(&self) -> bool {
        matches!(self.state, SessionState::Ready { .. })
    }

    pub fn has_capability(&self, capability: &str) -> bool {
        matches!(&self.state, SessionState::Ready { capabilities, .. } if capabilities.contains(capability))
    }

    /// Handles a request before the session is ready. Returns the response for `initialize`,
    /// or the `protocol.not-initialized` error for anything else.
    pub fn handle_pre_ready(&mut self, id: RequestId, method: &str, params: &Value) -> Message {
        if method != INITIALIZE {
            return Message::err(
                id,
                Error::new("protocol.not-initialized").with("method", method),
            );
        }
        if self.is_ready() {
            return Message::err(id, Error::new("protocol.already-initialized"));
        }
        match self.initialize(params) {
            Ok(hello) => match serde_json::to_value(hello) {
                Ok(value) => Message::ok(id, value),
                Err(err) => Message::err(
                    id,
                    Error::new("protocol.encode-failed").with("reason", err.to_string()),
                ),
            },
            Err(error) => Message::err(id, error),
        }
    }

    fn initialize(&mut self, params: &Value) -> Result<ServerHello> {
        let hello: ClientHello = serde_json::from_value(params.clone())
            .map_err(|err| Error::new("protocol.hello.invalid").with("reason", err.to_string()))?;
        let client = hello.protocol_version;
        if client.major != self.supported.major {
            return Err(Error::new("protocol.version.unsupported")
                .with("client", client.to_string())
                .with("server", self.supported.to_string()));
        }
        let version = ProtocolVersion {
            major: client.major,
            minor: client.minor.min(self.supported.minor),
        };
        let capabilities: BTreeSet<String> = self
            .capabilities
            .intersection(&hello.capabilities)
            .cloned()
            .collect();
        self.state = SessionState::Ready {
            version,
            capabilities: capabilities.clone(),
            locale: hello.locale,
        };
        Ok(ServerHello {
            protocol_version: version,
            server_version: self.server_version.clone(),
            session_id: self.id.clone(),
            capabilities,
        })
    }
}

#[cfg(test)]
#[path = "handshake_test.rs"]
mod tests;
