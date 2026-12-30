//! Providers, roles and running a request.
//!
//! A provider is a plugin's contribution to the platform's `aiProvider` point: an id, a title,
//! the code that streams answers, and the models it offers (listed in the manifest, or asked of
//! the code when the user configures them, as with an OpenAI-compatible endpoint). A feature
//! asks for a *role*; the user's settings route each role to a provider, a model and an effort.
//! [`Ai::run`] sends a request through a [`Backend`] and retries what is worth retrying — but
//! only while nothing of the answer has reached the caller, so nothing is shown twice.

use std::sync::{Arc, RwLock};
use std::time::Duration;

use devforge_base::{CancellationToken, Error, ParamValue, PluginId, Result};
use serde::{Deserialize, Serialize};

use crate::model::{Accumulator, Delta, Effort, Embeddings, FimRequest, Request, Response};

/// What a feature asks a model for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AiRole {
    Chat,
    Agent,
    /// Rewriting a selection, quick fixes.
    Edit,
    /// Inline completion: fast, fill-in-the-middle.
    Completion,
    Embedding,
    /// Small tasks such as commit messages.
    Commit,
}

impl AiRole {
    pub const ALL: [Self; 6] = [
        Self::Chat,
        Self::Agent,
        Self::Edit,
        Self::Completion,
        Self::Embedding,
        Self::Commit,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Chat => "chat",
            Self::Agent => "agent",
            Self::Edit => "edit",
            Self::Completion => "completion",
            Self::Embedding => "embedding",
            Self::Commit => "commit",
        }
    }
}

/// What a model can do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Capability {
    Tools,
    Images,
    Thinking,
    /// Fill in the middle, for inline completion.
    Fim,
    Embedding,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelInfo {
    pub id: String,
    /// A message of the provider's plugin, or `None` to show the id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Tokens of context.
    pub context: u64,
    /// The most tokens of output.
    pub max_output: u32,
    #[serde(default)]
    pub capabilities: Vec<Capability>,
    /// The efforts it takes; empty when it takes none.
    #[serde(default)]
    pub efforts: Vec<Effort>,
}

impl ModelInfo {
    pub fn can(&self, capability: Capability) -> bool {
        self.capabilities.contains(&capability)
    }
}

/// A provider as a plugin declares it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderDef {
    /// `<plugin>.<id>`.
    pub id: String,
    pub plugin: PluginId,
    /// A message of the plugin.
    pub title: String,
    /// The code that streams answers.
    pub implementation: String,
    #[serde(default)]
    pub models: Vec<ModelInfo>,
    /// Whether the code lists more models (configured by the user).
    #[serde(default)]
    pub dynamic_models: bool,
    /// The hosts it sends to, for the user to see.
    #[serde(default)]
    pub hosts: Vec<String>,
}

/// Where a role goes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Route {
    pub provider: String,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<Effort>,
}

/// Reaches providers: the desktop calls the plugin's code, tests answer themselves.
pub trait Backend: Send + Sync {
    /// Streams the answer of `provider`'s `model` to `request`, handing each delta to `sink`
    /// in order, until the answer ends, `token` is cancelled or it fails.
    fn stream(
        &self,
        provider: &ProviderDef,
        model: &str,
        request: &Request,
        token: &CancellationToken,
        sink: &mut dyn FnMut(Delta),
    ) -> Result<()>;

    /// The text `provider`'s `model` fills in between `request`'s prefix and suffix.
    fn fim(
        &self,
        provider: &ProviderDef,
        model: &str,
        _request: &FimRequest,
        _token: &CancellationToken,
    ) -> Result<String> {
        Err(Error::new("ai.fim-unsupported")
            .with("provider", provider.id.as_str())
            .with("model", model))
    }

    /// The vectors `provider`'s `model` makes of `texts`.
    fn embed(
        &self,
        provider: &ProviderDef,
        model: &str,
        _texts: &[String],
        _token: &CancellationToken,
    ) -> Result<Embeddings> {
        Err(embedding_unsupported(&provider.id, model))
    }

    /// The models `provider` lists in code (for one with `dynamic_models`).
    fn models(&self, _provider: &ProviderDef) -> Result<Vec<ModelInfo>> {
        Ok(Vec::new())
    }
}

pub fn embedding_unsupported(provider: &str, model: &str) -> Error {
    Error::new("ai.embedding-unsupported")
        .with("provider", provider)
        .with("model", model)
}

/// How often and how long to retry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryPolicy {
    /// Attempts in all, the first included.
    pub attempts: u32,
    /// The wait before the second attempt; it doubles after each.
    pub base: Duration,
    /// The longest wait, also for a provider's `retryAfterMs`.
    pub max: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            attempts: 3,
            base: Duration::from_secs(1),
            max: Duration::from_secs(30),
        }
    }
}

/// Whether trying again may help: rate limits, overload, an unreachable provider, a dropped
/// connection or a timeout. Never a refusal, bad credentials or a bad request.
pub fn retriable(error: &Error) -> bool {
    match error.code() {
        "ai.rate-limited" | "ai.overloaded" | "ai.provider-unavailable" => true,
        "download.network" => matches!(
            error.param("reason"),
            Some(ParamValue::Text(reason))
                if matches!(reason.as_str(), "timeout" | "connection-failed" | "connection reset" | "ConnectionReset" | "UnexpectedEof")
        ),
        _ => false,
    }
}

/// The wait a provider asked for, if any.
fn retry_after(error: &Error) -> Option<Duration> {
    match error.param("retryAfterMs") {
        Some(ParamValue::Int(ms)) => u64::try_from(*ms).ok().map(Duration::from_millis),
        _ => None,
    }
}

/// Waits `pause` unless `token` is cancelled first; `false` when it was.
fn sleep(pause: Duration, token: &CancellationToken) -> bool {
    let until = std::time::Instant::now() + pause;
    loop {
        if token.is_cancelled() {
            return false;
        }
        let left = until.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            return true;
        }
        std::thread::sleep(left.min(Duration::from_millis(20)));
    }
}

/// The providers plugins contributed, and running requests through them.
pub struct Ai {
    providers: RwLock<Vec<ProviderDef>>,
    backend: Arc<dyn Backend>,
    retry: RetryPolicy,
}

impl std::fmt::Debug for Ai {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ai")
            .field("providers", &self.providers())
            .finish_non_exhaustive()
    }
}

impl Ai {
    pub fn new(backend: Arc<dyn Backend>) -> Self {
        Self {
            providers: RwLock::new(Vec::new()),
            backend,
            retry: RetryPolicy::default(),
        }
    }

    #[must_use]
    pub fn with_retry(mut self, retry: RetryPolicy) -> Self {
        self.retry = retry;
        self
    }

    pub fn add(&self, provider: ProviderDef) {
        let mut providers = self.providers.write().unwrap_or_else(|p| p.into_inner());
        providers.retain(|p| p.id != provider.id);
        providers.push(provider);
        providers.sort_by(|a, b| a.id.cmp(&b.id));
    }

    pub fn remove_plugin(&self, plugin: &PluginId) {
        self.providers
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .retain(|p| &p.plugin != plugin);
    }

    pub fn providers(&self) -> Vec<ProviderDef> {
        self.providers
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    pub fn provider(&self, id: &str) -> Result<ProviderDef> {
        self.providers()
            .into_iter()
            .find(|p| p.id == id)
            .ok_or_else(|| Error::new("ai.provider-unknown").with("provider", id))
    }

    /// Where `role` goes, from the user's choice (`None` when they made none). Errors:
    /// `ai.not-configured` (`role`), `ai.provider-unknown`, `ai.model-unknown` for a model the
    /// provider does not list (providers listing models in code accept any).
    pub fn route(&self, role: AiRole, chosen: Option<&Route>) -> Result<Route> {
        let chosen =
            chosen.ok_or_else(|| Error::new("ai.not-configured").with("role", role.as_str()))?;
        let provider = self.provider(&chosen.provider)?;
        if !provider.dynamic_models && !provider.models.iter().any(|m| m.id == chosen.model) {
            return Err(Error::new("ai.model-unknown")
                .with("provider", provider.id.as_str())
                .with("model", chosen.model.as_str()));
        }
        Ok(chosen.clone())
    }

    /// The models of `provider`: those it declares, then those its code lists that it does not.
    pub fn models(&self, provider: &str) -> Result<Vec<ModelInfo>> {
        let provider = self.provider(provider)?;
        let mut models = provider.models.clone();
        if provider.dynamic_models {
            for model in self.backend.models(&provider)? {
                if !models.iter().any(|m| m.id == model.id) {
                    models.push(model);
                }
            }
        }
        Ok(models)
    }

    /// What `route`'s model fills in for `request`, retried like [`Self::run`]. Errors:
    /// `ai.fim-unsupported` for a declared model without the `fim` capability.
    pub fn fim(
        &self,
        route: &Route,
        request: &FimRequest,
        token: &CancellationToken,
    ) -> Result<String> {
        let provider = self.provider(&route.provider)?;
        let declared = provider.models.iter().find(|m| m.id == route.model);
        if declared.is_some_and(|m| !m.can(Capability::Fim)) {
            return Err(Error::new("ai.fim-unsupported")
                .with("provider", provider.id.as_str())
                .with("model", route.model.as_str()));
        }
        self.retrying(token, || {
            self.backend.fim(&provider, &route.model, request, token)
        })
    }

    /// The vectors `route`'s model makes of `texts`, one for each and all of one length, retried
    /// like [`Self::run`]. Errors: `ai.embedding-unsupported` for a declared model without the
    /// `embedding` capability, `ai.stream-invalid` for an answer that does not fit the texts.
    pub fn embed(
        &self,
        route: &Route,
        texts: &[String],
        token: &CancellationToken,
    ) -> Result<Embeddings> {
        let provider = self.provider(&route.provider)?;
        let declared = provider.models.iter().find(|m| m.id == route.model);
        if declared.is_some_and(|m| !m.can(Capability::Embedding)) {
            return Err(embedding_unsupported(&provider.id, &route.model));
        }
        let made = self.retrying(token, || {
            self.backend.embed(&provider, &route.model, texts, token)
        })?;
        let length = made.vectors.first().map_or(0, Vec::len);
        let fits = made.vectors.len() == texts.len()
            && (texts.is_empty() || length > 0)
            && made.vectors.iter().all(|v| v.len() == length);
        if !fits {
            return Err(
                Error::new("ai.stream-invalid").with("reason", "the vectors do not fit the texts")
            );
        }
        Ok(made)
    }

    /// Runs `attempt` until it succeeds, fails for good or runs out of attempts.
    fn retrying<T>(
        &self,
        token: &CancellationToken,
        mut attempt: impl FnMut() -> Result<T>,
    ) -> Result<T> {
        let mut wait = self.retry.base;
        let mut tried = 1;
        loop {
            let failure = match attempt() {
                Ok(value) => return Ok(value),
                Err(_) if token.is_cancelled() => return Err(Error::cancelled()),
                Err(error) => error,
            };
            if tried >= self.retry.attempts || !retriable(&failure) {
                return Err(failure);
            }
            let pause = retry_after(&failure).unwrap_or(wait).min(self.retry.max);
            if !sleep(pause, token) {
                return Err(Error::cancelled());
            }
            wait = (wait * 2).min(self.retry.max);
            tried += 1;
        }
    }

    /// Sends `request` where `route` says, handing deltas to `sink` as they come, and answers
    /// the complete response. Retries a failure worth retrying (see [`retriable`]) as long as
    /// no delta has reached `sink`, waiting longer each time, or as long as the provider asks.
    pub fn run(
        &self,
        route: &Route,
        request: &Request,
        token: &CancellationToken,
        sink: &mut dyn FnMut(&Delta),
    ) -> Result<Response> {
        let provider = self.provider(&route.provider)?;
        let mut request = request.clone();
        request.normalize();
        if route.effort.is_some() {
            request.options.effort = route.effort;
        }
        let mut wait = self.retry.base;
        let mut attempt = 1;
        loop {
            let mut accumulator = Accumulator::new();
            let mut delivered = false;
            let mut broken: Option<Error> = None;
            let outcome =
                self.backend
                    .stream(&provider, &route.model, &request, token, &mut |delta| {
                        if broken.is_some() {
                            return;
                        }
                        if let Err(error) = accumulator.push(delta.clone()) {
                            broken = Some(error);
                            return;
                        }
                        delivered = true;
                        sink(&delta);
                    });
            if token.is_cancelled() {
                return Err(Error::cancelled());
            }
            let failure = match (outcome, broken) {
                (_, Some(error)) => return Err(error),
                (Ok(()), None) => return accumulator.finish(),
                (Err(error), None) => error,
            };
            if delivered || attempt >= self.retry.attempts || !retriable(&failure) {
                return Err(failure);
            }
            let pause = retry_after(&failure).unwrap_or(wait).min(self.retry.max);
            if !sleep(pause, token) {
                return Err(Error::cancelled());
            }
            wait = (wait * 2).min(self.retry.max);
            attempt += 1;
        }
    }
}

#[cfg(test)]
#[path = "provider_test.rs"]
mod tests;
