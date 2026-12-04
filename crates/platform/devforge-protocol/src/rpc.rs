//! Request routing on the server and request/response correlation on the client.

use std::collections::HashMap;
use std::fmt;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};

use devforge_base::{CancellationToken, Error, Result};
use serde_json::Value;

use crate::handshake::{INITIALIZE, Session};
use crate::message::{Message, RequestId, validate_method};
use crate::transport::{Endpoint, Frame};

/// What a request handler gets besides its parameters.
#[derive(Debug, Clone)]
pub struct RequestContext {
    pub id: RequestId,
    /// Cancelled when the client sends `cancel` or disconnects.
    pub token: CancellationToken,
    endpoint: Endpoint,
}

impl RequestContext {
    /// Sends a partial result for this request.
    pub fn stream(&self, seq: u64, chunk: Value, done: bool) -> Result<()> {
        self.endpoint.send(&Message::Stream {
            id: self.id,
            seq,
            chunk,
            done,
        })
    }

    /// Sends bulk bytes tagged with this request.
    pub fn send_binary(&self, bytes: Vec<u8>) -> Result<()> {
        self.endpoint.send_binary(self.id, bytes)
    }
}

type RequestHandler = Arc<dyn Fn(Value, &RequestContext) -> Result<Value> + Send + Sync>;
type NotificationHandler = Arc<dyn Fn(Value) + Send + Sync>;

/// Method table of a server.
#[derive(Default, Clone)]
pub struct Router {
    requests: HashMap<String, RequestHandler>,
    notifications: HashMap<String, NotificationHandler>,
}

impl fmt::Debug for Router {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut methods: Vec<_> = self
            .requests
            .keys()
            .chain(self.notifications.keys())
            .collect();
        methods.sort();
        f.debug_struct("Router").field("methods", &methods).finish()
    }
}

impl Router {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn request(
        &mut self,
        method: &str,
        handler: impl Fn(Value, &RequestContext) -> Result<Value> + Send + Sync + 'static,
    ) -> Result<&mut Self> {
        validate_method(method)?;
        if method == INITIALIZE || self.requests.contains_key(method) {
            return Err(Error::new("protocol.method.duplicate").with("method", method));
        }
        self.requests.insert(method.to_string(), Arc::new(handler));
        Ok(self)
    }

    pub fn notification(
        &mut self,
        method: &str,
        handler: impl Fn(Value) + Send + Sync + 'static,
    ) -> Result<&mut Self> {
        validate_method(method)?;
        if self.notifications.contains_key(method) {
            return Err(Error::new("protocol.method.duplicate").with("method", method));
        }
        self.notifications
            .insert(method.to_string(), Arc::new(handler));
        Ok(self)
    }
}

/// Serves `router` on `endpoint` until the peer disconnects. Each request runs on its own
/// thread so a slow request never blocks cancellation or other requests.
pub fn serve(endpoint: Endpoint, mut session: Session, router: Router) -> JoinHandle<()> {
    thread::Builder::new()
        .name("devforge-dfp-server".into())
        .spawn(move || {
            let running: Arc<Mutex<HashMap<RequestId, CancellationToken>>> = Arc::default();
            while let Ok(message) = endpoint.recv() {
                match message {
                    Message::Request { id, method, params } if !session.is_ready() => {
                        let reply = session.handle_pre_ready(id, &method, &params);
                        if endpoint.send(&reply).is_err() {
                            break;
                        }
                    }
                    Message::Request { id, method, params } => {
                        let Some(handler) = router.requests.get(&method).cloned() else {
                            let error = if method == INITIALIZE {
                                Error::new("protocol.already-initialized")
                            } else {
                                Error::new("protocol.method.not-found").with("method", &*method)
                            };
                            let _ = endpoint.send(&Message::err(id, error));
                            continue;
                        };
                        let token = CancellationToken::new();
                        lock(&running).insert(id, token.clone());
                        let context = RequestContext {
                            id,
                            token,
                            endpoint: endpoint.clone(),
                        };
                        let running = Arc::clone(&running);
                        let spawned = thread::Builder::new()
                            .name(format!("devforge-dfp-{method}"))
                            .spawn(move || {
                                let outcome =
                                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                        handler(params, &context)
                                    }))
                                    .unwrap_or_else(|_| {
                                        Err(Error::new("protocol.handler.panicked")
                                            .with("method", &*method))
                                    });
                                lock(&running).remove(&id);
                                let reply = match outcome {
                                    Ok(value) => Message::ok(id, value),
                                    Err(error) => Message::err(id, error),
                                };
                                let _ = context.endpoint.send(&reply);
                            });
                        if spawned.is_err() {
                            let _ = endpoint
                                .send(&Message::err(id, Error::new("protocol.server.busy")));
                        }
                    }
                    Message::Notification { method, params } if session.is_ready() => {
                        if let Some(handler) = router.notifications.get(&method)
                            && std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                handler(params)
                            }))
                            .is_err()
                        {
                            tracing::warn!(method, "notification handler panicked");
                        }
                    }
                    Message::Cancel { id } => {
                        if let Some(token) = lock(&running).get(&id) {
                            token.cancel();
                        }
                    }
                    _ => {}
                }
            }
            for token in lock(&running).values() {
                token.cancel();
            }
        })
        .unwrap_or_else(|_| {
            thread::spawn(|| tracing::error!("failed to start the protocol server"))
        })
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

/// Receives notifications and stream chunks pushed by the server.
pub type NotificationSink = Box<dyn Fn(Message) + Send>;

type Pending = Arc<Mutex<HashMap<RequestId, Sender<Result<Value>>>>>;

/// The client side: blocking requests correlated by id, pushes forwarded to a sink.
pub struct Client {
    endpoint: Endpoint,
    pending: Pending,
    next_id: Mutex<u64>,
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Client").finish_non_exhaustive()
    }
}

impl Client {
    pub fn new(endpoint: Endpoint, sink: NotificationSink) -> Self {
        let pending: Pending = Arc::default();
        let reader_pending = Arc::clone(&pending);
        let reader = endpoint.clone();
        let _ = thread::Builder::new()
            .name("devforge-dfp-client".into())
            .spawn(move || {
                loop {
                    let frame = match reader.recv_frame(None) {
                        Ok(Some(frame)) => frame,
                        Ok(None) => continue,
                        Err(_) => break,
                    };
                    let Frame::Text(text) = frame else {
                        // Binary frames are consumed by dedicated bulk readers.
                        continue;
                    };
                    match crate::message::decode(&text) {
                        Ok(message @ Message::Response { .. }) => {
                            if let Some((id, outcome)) = message.into_outcome()
                                && let Some(waiter) = lock(&reader_pending).remove(&id)
                            {
                                let _ = waiter.send(outcome);
                            }
                        }
                        Ok(other) => sink(other),
                        Err(error) => {
                            tracing::warn!(code = error.code(), "dropping malformed message")
                        }
                    }
                }
                // Peer gone: fail every waiting request.
                for (_, waiter) in lock(&reader_pending).drain() {
                    let _ = waiter.send(Err(Error::new("protocol.transport.closed")));
                }
            });
        Self {
            endpoint,
            pending,
            next_id: Mutex::new(0),
        }
    }

    fn next_id(&self) -> RequestId {
        let mut next = lock(&self.next_id);
        *next += 1;
        RequestId(*next)
    }

    /// Sends a request and blocks for its response. If `token` is cancelled meanwhile, a
    /// `cancel` is sent and the call keeps waiting for the server's final answer.
    pub fn request(
        &self,
        method: &str,
        params: Value,
        token: Option<&CancellationToken>,
    ) -> Result<Value> {
        let id = self.next_id();
        let (sender, receiver) = mpsc::channel();
        lock(&self.pending).insert(id, sender);
        if let Err(error) = self.endpoint.send(&Message::Request {
            id,
            method: method.to_string(),
            params,
        }) {
            lock(&self.pending).remove(&id);
            return Err(error);
        }
        let mut cancel_sent = false;
        loop {
            match receiver.recv_timeout(std::time::Duration::from_millis(20)) {
                Ok(outcome) => return outcome,
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(Error::new("protocol.transport.closed"));
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if !cancel_sent && token.is_some_and(CancellationToken::is_cancelled) {
                        cancel_sent = true;
                        self.endpoint.send(&Message::Cancel { id })?;
                    }
                }
            }
        }
    }

    pub fn notify(&self, method: &str, params: Value) -> Result<()> {
        self.endpoint.send(&Message::notification(method, params))
    }
}

#[cfg(test)]
#[path = "rpc_test.rs"]
mod tests;
