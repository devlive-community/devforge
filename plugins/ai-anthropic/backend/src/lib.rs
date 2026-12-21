//! The Claude plugin's code: Claude models for the IDE's AI features (`aiProvider`) and the
//! user's API key on the Accounts page (`account`).
//!
//! Answers are asked with the official SDK, whose HTTP goes through the IDE's network (see
//! [`transport`]). The request is written in the Messages API's wire form and read by the SDK
//! (see [`wire`]); the stream's events go back to the IDE as `ai/delta` notes, and the event
//! `ai/cancel` stops an answer. The SDK does not retry: the IDE does, and only before any piece
//! of the answer was shown.

pub mod transport;
pub mod wire;

use std::collections::HashSet;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use anthropic::Client;
use anthropic::transport::TokioSleep;
use anthropic::types::beta::messages::MessageCreateParams;
use anthropic::types::models::ModelRetrieveParams;
use devforge_ai::{Delta, Request};
use devforge_base::{Error, Result};
use devforge_process_sdk::{Cx, Plugin};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::transport::{Bridge, Failure, Net};

/// The Claude API's address.
pub const DEFAULT_BASE_URL: &str = "https://api.anthropic.com";
/// The host of the account.
pub const HOST: &str = "api.anthropic.com";
/// The settings: another address for the API, and whether declined requests fall back.
pub const BASE_URL: &str = "ai-anthropic.baseUrl";
pub const FALLBACKS: &str = "ai-anthropic.fallbacks";
/// The secret holding the user's API key.
pub const KEY: &str = "apiKey";
/// Where the user makes a key.
pub const KEY_PAGE: &str = "https://platform.claude.com/docs/en/get-api-key";
/// The model a key is checked against.
const CHECK_MODEL: &str = "claude-opus-5-5";

/// What the core sends to stream an answer.
#[derive(Debug, Deserialize)]
pub struct StreamArgs {
    pub stream: String,
    pub model: String,
    pub request: Request,
}

/// Where an answer is asked.
#[derive(Clone)]
pub struct Endpoint {
    pub net: Arc<dyn Net>,
    pub key: String,
    pub base_url: String,
}

impl std::fmt::Debug for Endpoint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Endpoint")
            .field("base_url", &self.base_url)
            .finish_non_exhaustive()
    }
}

impl Endpoint {
    /// A client sending through the IDE's network, and where it keeps the network's failure.
    fn client(&self) -> Result<(Client, Failure)> {
        let failure = Failure::default();
        let client = Client::builder()
            .api_key(self.key.clone())
            .base_url(self.base_url.clone())
            .http_client(Bridge::new(Arc::clone(&self.net), Arc::clone(&failure)))
            .async_sleep(TokioSleep::new())
            .max_retries(0)
            .build()
            .map_err(|e| Error::new("ai.provider-unavailable").with("reason", e.to_string()))?;
        Ok((client, failure))
    }
}

#[derive(Debug, Default)]
pub struct AnthropicPlugin {
    runtime: OnceLock<tokio::runtime::Runtime>,
    /// The streams the IDE asked to stop.
    stopped: Mutex<HashSet<String>>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

/// The IDE's own error when its network failed, else `error`.
fn or_network(failure: &Failure, error: Error) -> Error {
    lock(failure).take().unwrap_or(error)
}

/// Waits until `stopped` says so, looking every 50 ms.
async fn until(stopped: &dyn Fn() -> bool) {
    while !stopped() {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

impl AnthropicPlugin {
    fn runtime(&self) -> Result<&tokio::runtime::Runtime> {
        if let Some(runtime) = self.runtime.get() {
            return Ok(runtime);
        }
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("anthropic")
            .enable_all()
            .build()
            .map_err(|e| Error::new("ai.provider-unavailable").with("reason", e.to_string()))?;
        Ok(self.runtime.get_or_init(|| runtime))
    }

    /// Streams the answer to `args`, handing `emit` the deltas of each event, until it ends,
    /// fails or `stopped` says so.
    pub fn answer(
        &self,
        endpoint: &Endpoint,
        args: &StreamArgs,
        fallbacks: bool,
        stopped: &dyn Fn() -> bool,
        emit: &mut dyn FnMut(Vec<Delta>),
    ) -> Result<Value> {
        let fallbacks = wire::falls_back(&args.model, fallbacks);
        let body = wire::body(&args.model, &args.request, fallbacks);
        let mut params: MessageCreateParams = serde_json::from_value(body)
            .map_err(|e| Error::new("ai.request-invalid").with("reason", e.to_string()))?;
        if fallbacks {
            params = params.add_beta(wire::FALLBACK_BETA);
        }
        let (client, failure) = endpoint.client()?;
        let outcome = self.runtime()?.block_on(async {
            let mut stream = tokio::select! {
                opened = client.beta().messages().create_stream(params) => {
                    opened.map_err(wire::call_error)?
                }
                () = until(stopped) => return Err(Error::cancelled()),
            };
            loop {
                let next = tokio::select! {
                    next = stream.try_next() => next,
                    () = until(stopped) => return Err(Error::cancelled()),
                };
                match next {
                    Ok(Some(event)) => {
                        let event = serde_json::to_value(&event).map_err(|e| {
                            Error::new("ai.stream-invalid").with("reason", e.to_string())
                        })?;
                        let deltas = wire::deltas(&event);
                        if !deltas.is_empty() {
                            emit(deltas);
                        }
                    }
                    Ok(None) => return Ok(json!({})),
                    Err(error) => return Err(wire::stream_error(error)),
                }
            }
        });
        outcome.map_err(|error| {
            if error.is_cancelled() {
                error
            } else {
                or_network(&failure, error)
            }
        })
    }

    /// Checks `key` with the API: a key it refuses is `ai.unauthorized`.
    pub fn check_key(&self, endpoint: &Endpoint) -> Result<()> {
        let (client, failure) = endpoint.client()?;
        let outcome = self.runtime()?.block_on(async {
            client
                .models()
                .retrieve(ModelRetrieveParams::new(CHECK_MODEL))
                .await
        });
        match outcome {
            Ok(_) => Ok(()),
            Err(error) => match or_network(&failure, wire::call_error(error)) {
                // The key was taken; the model is not offered to it.
                found if found.code() == "ai.request-invalid" => Ok(()),
                found => Err(found),
            },
        }
    }

    fn endpoint(cx: &Cx, key: String) -> Endpoint {
        let base_url = cx
            .setting(BASE_URL)
            .ok()
            .flatten()
            .and_then(|v| v.as_str().map(str::trim).map(str::to_string))
            .filter(|url| !url.is_empty())
            .unwrap_or_else(|| DEFAULT_BASE_URL.to_string());
        Endpoint {
            net: Arc::new(cx.host().clone()),
            key,
            base_url,
        }
    }

    fn stream(&self, cx: &Cx, args: Value) -> Result<Value> {
        let args: StreamArgs = serde_json::from_value(args)
            .map_err(|e| Error::new("ai.request-invalid").with("reason", e.to_string()))?;
        let key = cx
            .secret(KEY)?
            .ok_or_else(|| Error::new("ai.signed-out").with("provider", "Anthropic"))?;
        let fallbacks = cx
            .setting(FALLBACKS)
            .ok()
            .flatten()
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let endpoint = Self::endpoint(cx, key);
        let name = args.stream.clone();
        let stopped = || cx.cancelled() || lock(&self.stopped).contains(&name);
        let outcome = self.answer(&endpoint, &args, fallbacks, &stopped, &mut |deltas| {
            let _ = cx.notify("ai/delta", json!({ "stream": name, "deltas": deltas }));
        });
        lock(&self.stopped).remove(&name);
        outcome
    }

    fn account(key: &str) -> Value {
        let tail: String = key
            .chars()
            .rev()
            .take(4)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        json!({ "id": "anthropic", "host": HOST, "login": format!("…{tail}") })
    }

    fn accounts(&self, cx: &Cx, method: &str, args: Value) -> Result<Value> {
        match method {
            "accounts" => Ok(match cx.secret(KEY)? {
                Some(key) => json!([Self::account(&key)]),
                None => json!([]),
            }),
            "signInMethods" => Ok(json!({ "device": false, "tokenPage": KEY_PAGE })),
            "tokenSignIn" => {
                let key = args["token"].as_str().map(str::trim).unwrap_or_default();
                if key.is_empty() {
                    return Err(Error::new("ai.unauthorized").with("reason", "no key"));
                }
                self.check_key(&Self::endpoint(cx, key.to_string()))?;
                cx.set_secret(KEY, key)?;
                Ok(Self::account(key))
            }
            "signOut" => {
                cx.delete_secret(KEY)?;
                Ok(Value::Null)
            }
            "credential" => Ok(Value::Null),
            _ => Err(Error::new("plugin.extension.unsupported")
                .with("implementation", "accounts")
                .with("method", method)),
        }
    }
}

impl Plugin for AnthropicPlugin {
    fn event(&self, _cx: &Cx, topic: &str, event: Value) {
        if topic == "ai/cancel"
            && let Some(stream) = event["stream"].as_str()
        {
            lock(&self.stopped).insert(stream.to_string());
        }
    }

    fn call_extension(
        &self,
        cx: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        match (implementation, method) {
            ("provider", "stream") => self.stream(cx, args),
            ("accounts", _) => self.accounts(cx, method, args),
            _ => Err(Error::new("plugin.extension.unsupported")
                .with("implementation", implementation)
                .with("method", method)),
        }
    }
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
