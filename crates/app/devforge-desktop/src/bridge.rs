//! The DevForge Protocol between the page and the core.
//!
//! The page talks to the core through two commands only: `dfp_connect` hands the shell a
//! channel for everything the core sends, `dfp_send` carries one message to the core. The
//! shell does not look at what passes, apart from decoding messages from the page (so a
//! malformed one fails at once, with an error the page can show). Control messages reach the
//! page as JSON; bulk data as bytes, the request id (8 bytes, big-endian) in front.
//!
//! Each window has its own session. Every `dfp_connect` from a window starts a new one (a
//! reloaded page handshakes again); the window's previous session is closed, which cancels its
//! running requests.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

use devforge_base::{Error, Result};
use devforge_protocol::{Endpoint, Frame, RequestId, Router, Session, decode, in_proc_pair, serve};

/// How often the pump looks whether its session was replaced.
const POLL: Duration = Duration::from_millis(100);

/// A frame on its way to the page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outbound {
    /// One JSON-encoded message.
    Json(String),
    /// Request id, then the bulk bytes.
    Bytes(Vec<u8>),
}

/// Bulk bytes for request `id` as the page receives them.
pub fn bulk_frame(id: RequestId, bytes: &[u8]) -> Vec<u8> {
    let mut frame = Vec::with_capacity(8 + bytes.len());
    frame.extend_from_slice(&id.0.to_be_bytes());
    frame.extend_from_slice(bytes);
    frame
}

/// Creates the server side of a new session of a window (by label), given the core's end of
/// its connection.
pub type CoreFactory = dyn Fn(&str, &Endpoint) -> (Session, Router) + Send + Sync;

struct Connection {
    endpoint: Endpoint,
    closed: Arc<AtomicBool>,
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::SeqCst);
    }
}

pub struct Bridge {
    core: Arc<CoreFactory>,
    /// The session of each window, by window label.
    connections: Mutex<HashMap<String, Connection>>,
}

impl std::fmt::Debug for Bridge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Bridge")
            .field("connected", &self.lock().len())
            .finish_non_exhaustive()
    }
}

impl Bridge {
    pub fn new(core: Arc<CoreFactory>) -> Self {
        Self {
            core,
            connections: Mutex::new(HashMap::new()),
        }
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, Connection>> {
        self.connections.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Starts a new session for `window` whose output goes to `deliver`, closing the window's
    /// previous one. `deliver` returns `false` once the page is gone; the session then closes.
    pub fn connect(
        &self,
        window: &str,
        deliver: impl Fn(Outbound) -> bool + Send + 'static,
    ) -> Result<()> {
        let (page, core) = in_proc_pair();
        let (session, router) = (self.core)(window, &core);
        let closed = Arc::new(AtomicBool::new(false));
        let pump = {
            let page = page.clone();
            let closed = Arc::clone(&closed);
            thread::Builder::new()
                .name("devforge-dfp-bridge".into())
                .spawn(move || pump(&page, &closed, &deliver))
                .map_err(|e| {
                    Error::new("protocol.bridge.start-failed").with("reason", e.to_string())
                })?
        };
        drop(pump);
        // Replacing the connection drops the old one, which stops its pump; the old server
        // then sees its client gone and cancels what it still runs.
        self.lock().insert(
            window.to_string(),
            Connection {
                endpoint: page,
                closed,
            },
        );
        serve(core, session, router);
        Ok(())
    }

    /// Passes one JSON message from `window`'s page to the core.
    pub fn send(&self, window: &str, text: &str) -> Result<()> {
        let message = decode(text)?;
        let connections = self.lock();
        let connection = connections
            .get(window)
            .ok_or_else(|| Error::new("protocol.transport.closed"))?;
        connection.endpoint.send(&message)
    }

    /// Closes `window`'s session, if any, e.g. when the window closes.
    pub fn disconnect(&self, window: &str) {
        self.lock().remove(window);
    }
}

fn pump(page: &Endpoint, closed: &AtomicBool, deliver: &dyn Fn(Outbound) -> bool) {
    while !closed.load(Ordering::SeqCst) {
        let frame = match page.recv_frame(Some(POLL)) {
            Ok(Some(frame)) => frame,
            Ok(None) => continue,
            Err(_) => break,
        };
        let outbound = match frame {
            Frame::Text(text) => Outbound::Json(text),
            Frame::Binary { id, bytes } => Outbound::Bytes(bulk_frame(id, &bytes)),
        };
        if !deliver(outbound) {
            closed.store(true, Ordering::SeqCst);
        }
    }
}

#[cfg(test)]
#[path = "bridge_test.rs"]
mod tests;
