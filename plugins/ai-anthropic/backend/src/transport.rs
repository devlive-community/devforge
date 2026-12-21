//! The SDK's HTTP transport: every request goes out through the IDE's network (`net/stream`),
//! so the user's proxy settings and the plugin's granted hosts apply, and the answer's body
//! comes back while it arrives.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use anthropic::transport::{AttemptOptions, Body, Bytes, HttpClient, TransportError, http};
use devforge_base::{Error, Result};
use devforge_process_sdk::{Host, StreamEnd, StreamPart, StreamRequest};
use tokio::sync::{mpsc, oneshot};

/// The longest one answer may take (the IDE's own limit for a stream).
pub const ANSWER_LIMIT: Duration = Duration::from_secs(60 * 60);

/// The IDE's network, or a stand-in in tests.
pub trait Net: Send + Sync + 'static {
    /// Sends `request` and hands `each` the answer's pieces until it returns `false`.
    fn stream(
        &self,
        request: &StreamRequest,
        each: &mut dyn FnMut(StreamPart) -> bool,
    ) -> Result<StreamEnd>;
}

impl Net for Host {
    fn stream(
        &self,
        request: &StreamRequest,
        each: &mut dyn FnMut(StreamPart) -> bool,
    ) -> Result<StreamEnd> {
        Host::stream(self, request, each)
    }
}

/// The last failure of the IDE's network: the SDK keeps only its text, the plugin answers with
/// the IDE's own code.
pub type Failure = Arc<Mutex<Option<Error>>>;

/// Sends the SDK's requests through a [`Net`].
#[derive(Clone)]
pub struct Bridge {
    net: Arc<dyn Net>,
    failure: Failure,
}

impl std::fmt::Debug for Bridge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Bridge").finish_non_exhaustive()
    }
}

impl Bridge {
    pub fn new(net: Arc<dyn Net>, failure: Failure) -> Self {
        Self { net, failure }
    }
}

type Head = Result<(u16, Vec<(String, String)>)>;

/// The SDK's kind of a failure of the IDE's network; the IDE's error is kept as its source.
fn transport_error(error: Error) -> TransportError {
    match error.code() {
        "download.network" => TransportError::connect(error),
        _ => TransportError::other(error),
    }
}

impl HttpClient for Bridge {
    async fn send(
        &self,
        request: http::Request<Body>,
        options: AttemptOptions,
    ) -> std::result::Result<http::Response<Body>, TransportError> {
        let (parts, body) = request.into_parts();
        let body = match body.try_into_bytes() {
            Ok(bytes) if bytes.is_empty() => None,
            Ok(bytes) => Some(String::from_utf8(bytes.to_vec()).map_err(TransportError::other)?),
            Err(_) => return Err(TransportError::other("a request body sent as a stream")),
        };
        let headers = parts
            .headers
            .iter()
            .filter_map(|(name, value)| {
                value
                    .to_str()
                    .ok()
                    .map(|value| (name.as_str().to_string(), value.to_string()))
            })
            .collect();
        let limit = options.timeout.unwrap_or(ANSWER_LIMIT).min(ANSWER_LIMIT);
        let request = StreamRequest {
            method: parts.method.as_str().to_string(),
            url: parts.uri.to_string(),
            headers,
            body,
            sse: false,
            timeout_ms: u64::try_from(limit.as_millis()).ok(),
            on_behalf_of: None,
        };
        let (head_sender, head) = oneshot::channel::<Head>();
        let (chunk_sender, chunks) = mpsc::unbounded_channel::<Result<Bytes>>();
        let net = Arc::clone(&self.net);
        let failure = Arc::clone(&self.failure);
        std::thread::Builder::new()
            .name("anthropic-http".into())
            .spawn(move || {
                let mut head_sender = Some(head_sender);
                let outcome = net.stream(&request, &mut |part| match part {
                    StreamPart::Head {
                        status, headers, ..
                    } => head_sender
                        .take()
                        .is_none_or(|sender| sender.send(Ok((status, headers))).is_ok()),
                    // The SDK dropped the body: stop reading.
                    StreamPart::Data(text) => chunk_sender.send(Ok(Bytes::from(text))).is_ok(),
                    StreamPart::Event { .. } => true,
                });
                if let Err(error) = outcome {
                    *failure.lock().unwrap_or_else(|p| p.into_inner()) = Some(error.clone());
                    match head_sender.take() {
                        Some(sender) => drop(sender.send(Err(error))),
                        None => drop(chunk_sender.send(Err(error))),
                    }
                }
            })
            .map_err(TransportError::other)?;
        let (status, headers) = match head.await {
            Ok(Ok(head)) => head,
            Ok(Err(error)) => return Err(transport_error(error)),
            Err(_) => return Err(TransportError::connect("the IDE's network sent no answer")),
        };
        let mut response = http::Response::builder().status(status);
        for (name, value) in headers {
            response = response.header(name, value);
        }
        let stream = futures_util::stream::unfold(chunks, |mut chunks| async move {
            chunks.recv().await.map(|chunk| (chunk, chunks))
        });
        response
            .body(Body::from_stream(stream))
            .map_err(TransportError::other)
    }
}
