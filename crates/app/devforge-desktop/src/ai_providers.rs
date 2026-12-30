//! AI providers as plugins.
//!
//! A plugin offers models by contributing to [`AI_PROVIDER_POINT`] with code:
//!
//! ```toml
//! [[extensions."org.devlive.devforge.platform.aiProvider"]]
//! id = "anthropic"
//! title = "provider.anthropic"            # a message of the plugin
//! impl = "provider"
//! hosts = ["api.anthropic.com"]           # where it sends, for the user to see
//! dynamicModels = false                   # true: the code lists models the user configured
//!
//! [[extensions."org.devlive.devforge.platform.aiProvider".models]]
//! id = "claude-opus-5-5"
//! context = 1000000
//! maxOutput = 128000
//! capabilities = ["tools", "images", "thinking"]
//! efforts = ["low", "medium", "high", "xhigh", "max"]
//! ```
//!
//! Every call to the code names the provider as the plugin did (`provider`, here `anthropic`),
//! for a plugin offering several with one implementation.
//!
//! To answer, the core calls the code's `stream` method with `{stream, model, request}` (the
//! request in the provider-neutral form of `devforge-ai`). While it works the plugin sends the
//! notification `ai/delta` (`{stream, delta}` or `{stream, deltas: [...]}`) for each piece of
//! the answer, in order, and answers the call once the answer ended (or with an error code such
//! as `ai.unauthorized`, `ai.rate-limited` with `retryAfterMs`, `ai.overloaded`). When the user
//! stops the answer the plugin gets the event [`CANCEL_EVENT`] (`{stream}`) and should end the
//! call soon. With `dynamicModels`, the code's `models` method answers `[ModelInfo]`. A model
//! with the `fim` capability fills in the middle through the code's `fim` method (`{model,
//! request: {prefix, suffix, maxTokens, stop}}` → `{text}`). A model that turns texts into
//! vectors does so through the code's `embed` method (`{model, texts}` → `{vectors, tokens?}`,
//! a vector for each text in their order).
//!
//! The page lists providers with `ai/providers`, and a provider's models with `ai/models`
//! (`{provider}`).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;

use devforge_ai::{
    Ai, Backend, Delta, Embeddings, FimRequest, ModelInfo, ProviderDef, Request,
    embedding_unsupported,
};
use devforge_base::{CancellationToken, Error, PluginId, Result};
use devforge_plugin_manifest::Manifest;
use devforge_protocol::Router;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::plugins::Plugins;
use crate::sessions::{from_value, lock, to_value};

pub const AI_PROVIDER_POINT: &str = "org.devlive.devforge.platform.aiProvider";
/// The event telling a provider plugin to stop an answer.
pub const CANCEL_EVENT: &str = "ai/cancel";
/// The notification a provider plugin sends pieces of an answer with.
pub const DELTA: &str = "ai/delta";
/// The method of a provider's code that streams an answer.
const STREAM: &str = "stream";
/// The longest one answer may take.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(60 * 60);
/// How long a provider may take to end after it was told to stop.
const STOP_GRACE: Duration = Duration::from_secs(10);
/// The longest it may take to turn one lot of texts into vectors, also on this computer.
const EMBED_TIMEOUT: Duration = Duration::from_secs(120);
/// The longest a fill-in-the-middle answer may take.
const FIM_TIMEOUT: Duration = Duration::from_secs(30);
/// The longest listing a provider's models may take.
const MODELS_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Payload {
    id: String,
    title: String,
    #[serde(rename = "impl")]
    implementation: String,
    #[serde(default)]
    models: Vec<ModelInfo>,
    #[serde(default)]
    dynamic_models: bool,
    #[serde(default)]
    hosts: Vec<String>,
}

/// An `aiProvider` extension of `manifest`.
pub fn provider_def(manifest: &Manifest, payload: &Value) -> Result<ProviderDef> {
    let plugin = manifest.id();
    let invalid = |reason: &str| {
        Error::new("plugin.extension.invalid")
            .with("plugin", plugin.as_str())
            .with("point", AI_PROVIDER_POINT)
            .with("reason", reason)
    };
    let payload: Payload =
        serde_json::from_value(payload.clone()).map_err(|e| invalid(&e.to_string()))?;
    if payload.id.is_empty() || payload.id.contains(char::is_whitespace) {
        return Err(invalid("an id without spaces"));
    }
    if payload.models.is_empty() && !payload.dynamic_models {
        return Err(invalid("models, or dynamicModels"));
    }
    if let Some(model) = payload
        .models
        .iter()
        .find(|m| m.id.is_empty() || m.context == 0 || m.max_output == 0)
    {
        return Err(invalid(&format!(
            "model {:?} needs an id, a context and a maxOutput",
            model.id
        )));
    }
    Ok(ProviderDef {
        id: format!("{plugin}.{}", payload.id),
        plugin: plugin.clone(),
        title: payload.title,
        implementation: payload.implementation,
        models: payload.models,
        dynamic_models: payload.dynamic_models,
        hosts: payload.hosts,
    })
}

/// The provider's id as its plugin named it.
fn local_id(provider: &ProviderDef) -> &str {
    provider
        .id
        .strip_prefix(provider.plugin.as_str())
        .and_then(|rest| rest.strip_prefix('.'))
        .unwrap_or(&provider.id)
}

enum Piece {
    Delta(Delta),
    Done(Result<Value>),
}

/// Reaches provider plugins: calls their code and passes their `ai/delta` notes on.
#[derive(Default)]
pub struct PluginBackend {
    plugins: OnceLock<Weak<Plugins>>,
    next: AtomicU64,
    /// Answers being streamed, by stream name: the plugin answering and where pieces go.
    streams: Mutex<HashMap<String, (PluginId, mpsc::Sender<Piece>)>>,
}

impl std::fmt::Debug for PluginBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PluginBackend").finish_non_exhaustive()
    }
}

#[derive(Debug, Deserialize)]
struct DeltaNote {
    stream: String,
    #[serde(default)]
    delta: Option<Delta>,
    #[serde(default)]
    deltas: Vec<Delta>,
}

impl PluginBackend {
    pub fn set_plugins(&self, plugins: Weak<Plugins>) {
        let _ = self.plugins.set(plugins);
    }

    fn plugins(&self) -> Result<Arc<Plugins>> {
        self.plugins
            .get()
            .and_then(Weak::upgrade)
            .ok_or_else(|| Error::new("ai.provider-unavailable"))
    }

    /// A provider plugin's `ai/delta` note; notes for a stream of another plugin, or of none,
    /// are dropped.
    pub fn note(&self, plugin: &PluginId, params: Value) {
        let Ok(note) = serde_json::from_value::<DeltaNote>(params) else {
            tracing::debug!(%plugin, "a provider sent a malformed delta");
            return;
        };
        let streams = lock(&self.streams);
        let Some((owner, sender)) = streams.get(&note.stream) else {
            return;
        };
        if owner != plugin {
            return;
        }
        for delta in note.delta.into_iter().chain(note.deltas) {
            let _ = sender.send(Piece::Delta(delta));
        }
    }
}

impl Backend for PluginBackend {
    fn stream(
        &self,
        provider: &ProviderDef,
        model: &str,
        request: &Request,
        token: &CancellationToken,
        sink: &mut dyn FnMut(Delta),
    ) -> Result<()> {
        let plugins = self.plugins()?;
        let name = format!("ai-{}", self.next.fetch_add(1, Ordering::Relaxed) + 1);
        let (sender, pieces) = mpsc::channel();
        lock(&self.streams).insert(name.clone(), (provider.plugin.clone(), sender.clone()));
        let args = json!({
            "provider": local_id(provider),
            "stream": name,
            "model": model,
            "request": request,
        });
        let caller = {
            let plugins = Arc::clone(&plugins);
            let (plugin, implementation) =
                (provider.plugin.clone(), provider.implementation.clone());
            std::thread::Builder::new()
                .name(format!("ai-provider {plugin}"))
                .spawn(move || {
                    let outcome = plugins.call_code_within(
                        &plugin,
                        &implementation,
                        STREAM,
                        &args,
                        ANSWER_TIMEOUT,
                    );
                    // The notes came before the answer, so they are queued already.
                    let _ = sender.send(Piece::Done(outcome));
                })
        };
        if let Err(error) = caller {
            lock(&self.streams).remove(&name);
            return Err(Error::new("ai.provider-unavailable").with("reason", error.to_string()));
        }
        let mut told_to_stop: Option<std::time::Instant> = None;
        let outcome = loop {
            match pieces.recv_timeout(Duration::from_millis(50)) {
                Ok(Piece::Delta(delta)) => {
                    if told_to_stop.is_none() {
                        sink(delta);
                    }
                }
                Ok(Piece::Done(done)) => break done.map(drop),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    break Err(Error::new("ai.provider-unavailable"));
                }
            }
            if token.is_cancelled() {
                match told_to_stop {
                    None => {
                        plugins.send_event(
                            &provider.plugin,
                            CANCEL_EVENT,
                            &json!({ "stream": name }),
                        );
                        told_to_stop = Some(std::time::Instant::now());
                    }
                    Some(since) if since.elapsed() > STOP_GRACE => break Err(Error::cancelled()),
                    Some(_) => {}
                }
            }
        };
        lock(&self.streams).remove(&name);
        if told_to_stop.is_some() {
            return Err(Error::cancelled());
        }
        outcome
    }

    fn fim(
        &self,
        provider: &ProviderDef,
        model: &str,
        request: &FimRequest,
        token: &CancellationToken,
    ) -> Result<String> {
        token.check()?;
        let answer = self.plugins()?.call_code_within(
            &provider.plugin,
            &provider.implementation,
            "fim",
            &json!({ "provider": local_id(provider), "model": model, "request": request }),
            FIM_TIMEOUT,
        )?;
        token.check()?;
        answer["text"]
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| Error::new("ai.stream-invalid").with("reason", "no text"))
    }

    fn embed(
        &self,
        provider: &ProviderDef,
        model: &str,
        texts: &[String],
        token: &CancellationToken,
    ) -> Result<Embeddings> {
        token.check()?;
        let answer = self
            .plugins()?
            .call_code_within(
                &provider.plugin,
                &provider.implementation,
                "embed",
                &json!({ "provider": local_id(provider), "model": model, "texts": texts }),
                EMBED_TIMEOUT,
            )
            .map_err(|error| match error.code() {
                "plugin.extension.unsupported" => embedding_unsupported(&provider.id, model),
                _ => error,
            })?;
        token.check()?;
        serde_json::from_value(answer)
            .map_err(|e| Error::new("ai.stream-invalid").with("reason", e.to_string()))
    }

    fn models(&self, provider: &ProviderDef) -> Result<Vec<ModelInfo>> {
        let answer = self.plugins()?.call_code_within(
            &provider.plugin,
            &provider.implementation,
            "models",
            &json!({ "provider": local_id(provider) }),
            MODELS_TIMEOUT,
        )?;
        serde_json::from_value(answer)
            .map_err(|e| Error::new("ai.stream-invalid").with("reason", e.to_string()))
    }
}

#[derive(Debug, Deserialize)]
struct ModelsParams {
    provider: String,
}

/// The routes of AI providers.
pub fn serve(ai: &Arc<Ai>, router: &mut Router) -> Result<()> {
    let listed = Arc::clone(ai);
    router.request("ai/providers", move |_params, _context| {
        to_value(&listed.providers())
    })?;
    let ai = Arc::clone(ai);
    router.request("ai/models", move |params, _context| {
        let params: ModelsParams = from_value(params)?;
        to_value(&ai.models(&params.provider)?)
    })?;
    Ok(())
}

#[cfg(test)]
#[path = "ai_providers_test.rs"]
mod tests;
