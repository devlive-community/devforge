//! DevForge Protocol (DFP): the only interface between the core and its frontends.
//!
//! Control messages are JSON objects tagged by `type`: requests, responses, notifications,
//! stream chunks and cancellations. Methods are named `namespace/method` (for example
//! `editor/didChange`). A session starts with the `initialize` handshake, which agrees on a
//! protocol version and on the capabilities both sides support.

mod handshake;
mod message;

pub use handshake::{
    ClientHello, PROTOCOL_VERSION, ProtocolVersion, ServerHello, Session, SessionState,
};
pub use message::{Message, RequestId, decode, encode, validate_method};
