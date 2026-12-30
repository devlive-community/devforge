//! The base of DevForge's AI features, knowing no provider.
//!
//! - [`model`]: messages made of blocks (text, images, tool calls and results, opaque thinking),
//!   requests, the deltas a provider streams and the [`Accumulator`] that turns them back into
//!   a message, refusing to treat a cut-off tool call as finished.
//! - [`provider`]: providers and their models as plugins declare them, the roles features ask
//!   for (chat, agent, edit, completion, embedding, commit), routing a role to a provider and
//!   model, and running a request with retries through a [`Backend`] that reaches the provider.
//! - [`agent`]: the agent loop, tool risks, the built-in modes' decisions and run budgets.
//! - [`compact`]: summaries that take the place of long conversations.
//!
//! Errors are codes: `ai.not-configured` (`role`), `ai.provider-unknown` (`provider`),
//! `ai.model-unknown` (`provider`, `model`), `ai.tool-input-invalid` (`tool`, `reason`),
//! `ai.stream-invalid` (`reason`), `ai.fim-unsupported` and `ai.embedding-unsupported` (`provider`, `model`), and the
//! providers' own (`ai.unauthorized`,
//! `ai.rate-limited` with `retryAfterMs`, `ai.overloaded`, `ai.provider-unavailable`, …).

pub mod agent;
pub mod compact;
pub mod context;
pub mod ignore;
pub mod model;
pub mod on_demand;
pub mod pieces;
pub mod policy;
pub mod provider;
pub mod redact;
pub mod schema;

pub use agent::{
    Answer, Budget, Call, Decision, Finish, Host, Outcome, Risk, Run, Step, ToolSpec,
    builtin_decision, offered,
};
pub use context::{
    Budgeted, ContextItem, Dropped, Origin, Priority, budget, estimate_tokens, render,
};
pub use ignore::Ignore;
pub use model::{
    Accumulator, Block, Delta, Effort, Embeddings, FimRequest, Message, Options, Picture, Request,
    Response, Role, StopReason, SystemPart, ToolDef, Usage,
};
pub use policy::{AgentMode, Confinement, Layer, Policy, Sandbox, Source};
pub use provider::{
    Ai, AiRole, Backend, Capability, ModelInfo, ProviderDef, RetryPolicy, Route,
    embedding_unsupported, retriable,
};
pub use redact::{Redactions, redact, redact_fim, redact_request, redact_texts};
