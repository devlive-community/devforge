//! Transports move frames between the two ends of a session. Control messages travel as JSON
//! text, exactly as they would over a socket, so the in-process transport exercises the same
//! encoding; bulk data travels as raw bytes tagged with the request it belongs to.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use devforge_base::{Error, Result};

use crate::message::{Message, RequestId, decode, encode};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Frame {
    /// A JSON-encoded [`Message`].
    Text(String),
    /// Bulk payload (MessagePack or another agreed format) for request `id`.
    Binary { id: RequestId, bytes: Vec<u8> },
}

/// One end of a bidirectional connection.
#[derive(Debug, Clone)]
pub struct Endpoint {
    outgoing: Sender<Frame>,
    incoming: Arc<Mutex<Receiver<Frame>>>,
}

/// Two connected endpoints in one process: (client, server).
pub fn in_proc_pair() -> (Endpoint, Endpoint) {
    let (to_server, server_in) = mpsc::channel();
    let (to_client, client_in) = mpsc::channel();
    (
        Endpoint {
            outgoing: to_server,
            incoming: Arc::new(Mutex::new(client_in)),
        },
        Endpoint {
            outgoing: to_client,
            incoming: Arc::new(Mutex::new(server_in)),
        },
    )
}

fn closed() -> Error {
    Error::new("protocol.transport.closed")
}

impl Endpoint {
    pub fn send(&self, message: &Message) -> Result<()> {
        self.outgoing
            .send(Frame::Text(encode(message)?))
            .map_err(|_| closed())
    }

    pub fn send_binary(&self, id: RequestId, bytes: Vec<u8>) -> Result<()> {
        self.outgoing
            .send(Frame::Binary { id, bytes })
            .map_err(|_| closed())
    }

    /// The next frame, or `Ok(None)` when `timeout` passes first.
    pub fn recv_frame(&self, timeout: Option<Duration>) -> Result<Option<Frame>> {
        let receiver = self.incoming.lock().unwrap_or_else(|p| p.into_inner());
        match timeout {
            None => receiver.recv().map(Some).map_err(|_| closed()),
            Some(timeout) => match receiver.recv_timeout(timeout) {
                Ok(frame) => Ok(Some(frame)),
                Err(RecvTimeoutError::Timeout) => Ok(None),
                Err(RecvTimeoutError::Disconnected) => Err(closed()),
            },
        }
    }

    /// The next control message, skipping binary frames.
    pub fn recv(&self) -> Result<Message> {
        loop {
            if let Some(Frame::Text(text)) = self.recv_frame(None)? {
                return decode(&text);
            }
        }
    }
}

#[cfg(test)]
#[path = "transport_test.rs"]
mod tests;
