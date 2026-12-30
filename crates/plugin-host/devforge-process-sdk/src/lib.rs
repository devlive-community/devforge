//! The process plugin protocol, and the runtime a process plugin's executable runs on.
//!
//! A process plugin is an executable in its plugin package. The IDE starts it and talks to it
//! over stdin/stdout:
//!
//! - **Framing**: each message is `Content-Length: <bytes>\r\n`, optional other headers, an
//!   empty line, then the body (UTF-8 JSON). Frames above 64 MiB are refused.
//! - **Messages**: JSON-RPC 2.0. Either side may send requests and notifications. Failures
//!   carry a platform error as `data: {code, params}`, with `message` set to the code.
//! - **Lifecycle**: `initialize`, then the `initialized` notification; `plugin/*` requests
//!   (activate, deactivate, handleCommand, uiRequest, viewPage, …) and the `plugin/handleEvent`
//!   notification; `shutdown`, then the `exit` notification.
//! - **To the plugin's UI**: the `ui/emit` notification (`{window?, topic, data}`) reaches the
//!   plugin's UI modules, in one window or in all; `view/changed` (`{provider}`) makes the
//!   plugin's declarative views that show `provider` load again.
//! - **To the IDE**: the plugin may ask too ([`Host::request`]): `extensions/list`
//!   (`{point}`) lists the extensions contributed to a point the plugin declares, and
//!   `extensions/call` (`{point, plugin, id?, method, args}`) calls one, which reaches the
//!   contributing plugin as `plugin/callExtension` (`{implementation, method, args}`);
//!   `services/call` (`{interface, method, args, timeoutMs?}`, see [`Host::call_service`])
//!   calls a service that a plugin it depends on declares (`[[services]]`), which reaches that
//!   plugin as `plugin/callService` (`{implementation, method, args, caller: {plugin, dir}}`,
//!   answered through a [`Reply`] so long work does not hold the plugin up); while it works,
//!   `services/note` (`{plugin, data}`, see [`Host::note_caller`]) tells a plugin that depends
//!   on it about the call, which gets the event [`SERVICE_NOTE`] (`{from, data}`);
//!   `net/fetch` (`{url, maxBytes?}` → `{status, contentType, text}`) reads from the network
//!   through the IDE's network settings, to hosts the plugin's manifest grants; `net/request`
//!   (see [`Host::http`]) sends a request of the plugin's own, any method, headers and body, and
//!   answers whatever the server says; `editor/text` (`{path}` → `{text}` or null, see
//!   [`Host::editor_text`]) reads a file as its editor holds it; `secrets/get`, `secrets/set`
//!   and `secrets/delete` (see [`Host::secret`]) keep the plugin's own secrets in the
//!   operating system's credential store.
//! - **Background tasks**: `task/start` (`{key, title, params?, cancellable?}`),
//!   `task/progress` (`{key, fraction?, step?}`), `task/log` (`{key, level?, text}`) and
//!   `task/end` (`{key, error?}`) show a task in the IDE's tasks panel ([`Task`]); the event
//!   [`TASK_CANCELLED`] (`{key}`) says the user cancelled one, [`TASK_RETRY`] (`{key}`) that
//!   the user starts again a retryable one that failed (`task/start` with `retryable`).
//! - **Projects**: the event [`PROJECT_OPENED`] (`{window, project}`) says a window shows a
//!   project. A plugin with `workspaceContains:<glob>` activation events is started first when
//!   the project has a matching file.
//! - **Notices**: `ui/notice` (see [`Host::notice`]) shows a line with buttons at the top of a
//!   window's editor area, or of every window without `window` ([`Host::notice_everywhere`]),
//!   `ui/clearNotice` takes it away; the events [`NOTICE_ACTION`]
//!   (`{window, id, action}`) and [`NOTICE_DISMISSED`] (`{window, id}`) say what the user did.
//! - **Settings**: `settings/get` (`{keys?}` → `{key: value}`) and `settings/set`
//!   (`{key, value}`) read and write the settings the plugin declares in its manifest
//!   ([`Host::settings`], [`Host::set_setting`]); the event [`SETTINGS_CHANGED`] (`{keys}`) says
//!   some of them changed.
//!
//! - **Project roots**: [`roots::project_roots`] finds a build tool's projects in an opened
//!   project, also in folders below it as the plugin's settings allow ([`roots::Nested`]).
//!
//! - **Cancellation**: `$/cancelRequest` (`{id}`) says the IDE gave up on a request: one not
//!   started yet is answered `cancelled` without being handled; one being handled sees it in
//!   [`Cx::cancelled`], and its further questions to the IDE fail.
//!
//! The IDE side lives in `devforge-process-host`. A plugin's executable implements [`Plugin`]
//! and calls [`serve`], which takes several calls at a time; or implements [`SerialPlugin`] and
//! calls [`serve_serial`], which takes one at a time, in order.

pub mod askpass;
pub mod contents;
mod context;
mod framing;
mod indentation;
mod jsonrpc;
mod pool;
pub mod project_files;
mod ran;
pub mod roots;
mod serial;
mod serve;
mod sync;
pub mod test_folder;

pub use context::Cx;

pub use framing::{MAX_FRAME_BYTES, read_frame, write_frame};
pub use indentation::Indentation;
pub use jsonrpc::{RpcError, RpcId, RpcMessage};
pub use ran::Ran;
pub use serial::SerialPlugin;
pub use serve::{
    AiAsk, AiComplete, Component, ContextFile, Contribution, DOWNLOAD_TIMEOUT, DownloadRequest,
    Downloaded, Fetched, Host, NOTICE_ACTION, NOTICE_DISMISSED, PROJECT_OPENED, PageRequest,
    Plugin, REQUEST_TIMEOUT, Reply, SEND_TIMEOUT, SERVICE_NOTE, SERVICE_TIMEOUT, SETTINGS_CHANGED,
    SendRequest, Sent, ServiceCall, ServiceCaller, StreamEnd, StreamPart, StreamRequest,
    TASK_CANCELLED, TASK_RETRY, Task, UiCaller, serve, serve_on, serve_serial, serve_serial_on,
};
pub use sync::{
    PluginMutex, PluginMutexGuard, PluginReadGuard, PluginRwLock, PluginWriteGuard, Serial, Turn,
};
