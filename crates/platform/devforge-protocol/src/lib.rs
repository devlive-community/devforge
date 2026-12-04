//! DevForge Protocol (DFP): the only interface between the core and its frontends.
//!
//! Control messages are JSON objects tagged by `type`: requests, responses, notifications,
//! stream chunks and cancellations. Methods are named `namespace/method` (for example
//! `editor/didChange`). A session starts with the `initialize` handshake, which agrees on a
//! protocol version and on the capabilities both sides support.

mod handshake;
mod message;
mod rpc;
mod transport;

pub use handshake::{
    ClientHello, INITIALIZE, PROTOCOL_VERSION, ProtocolVersion, ServerHello, Session, SessionState,
};
pub use message::{Message, RequestId, decode, encode, validate_method};
pub use rpc::{Client, NotificationSink, RequestContext, Router, serve};
pub use transport::{Endpoint, Frame, in_proc_pair};
