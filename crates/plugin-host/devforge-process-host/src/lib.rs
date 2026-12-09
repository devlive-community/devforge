//! The process plugin host. The protocol and the plugin side are in `devforge-process-sdk`.
//!
//! A process plugin is an executable shipped in the plugin package (`entry`, which may use
//! `{target}` for the target triple and `{exe}` for the platform's executable suffix). The
//! host starts it with a cleaned environment and talks to it over stdin/stdout:
//!
//! - **Framing**: each message is `Content-Length: <bytes>\r\n`, optional other headers, an
//!   empty line, then the body (UTF-8 JSON). Frames above 64 MiB are refused.
//! - **Messages**: JSON-RPC 2.0. Either side may send requests and notifications. Failures
//!   carry a platform error as `data: {code, params}`, with `message` set to the code.
//! - **Lifecycle**: the host sends `initialize` (`{pluginId, protocolVersion, host}`) and then
//!   the `initialized` notification; calls go through `plugin/*` methods mirroring the WASM
//!   plugin interface, plus `plugin/uiRequest` for calls from the plugin's own UI modules
//!   (`{caller: {window, project?}, method, params}`) and `plugin/viewPage` for the data of its
//!   declarative views (`{caller, provider, request: {parent?, query, offset, limit}}`);
//!   `ui/emit` from the plugin (`{window?, topic, data}`) goes to its UI modules and
//!   `view/changed` (`{provider}`) reloads its views; `shutdown` then the `exit` notification end the process, which is
//!   killed if it does not exit within the grace period. `$/cancelRequest` (`{id}`) asks the
//!   other side to drop a request that timed out.
//!
//! stderr is logged line by line under the plugin id; recent lines are kept for crash reports.
//! A [`Supervisor`] restarts a crashed plugin with exponential backoff and gives up after too
//! many crashes in a time window ([`RestartPolicy`]).

mod connection;
#[cfg(test)]
mod fixture;
mod launch;
mod loader;
mod restart;
mod supervisor;

pub use connection::{HostHandler, NoHost, ProcessPlugin};
pub use devforge_process_sdk::{
    MAX_FRAME_BYTES, RpcError, RpcId, RpcMessage, read_frame, write_frame,
};
pub use launch::{LaunchSpec, PROTOCOL_VERSION, TARGET_TRIPLE, resolve_entry};
pub use loader::ProcessLoader;
pub use restart::{CrashHistory, RestartDecision, RestartPolicy};
pub use supervisor::{Supervisor, SupervisorEvent};
