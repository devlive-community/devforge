//! Quitting: the application never quits without asking first, unless the user said not to
//! ask and nothing would be lost.
//!
//! A quit request (the Quit action, the system's quit) goes to [`QuitGuard::request`]. When
//! it should ask, the page of the window the request came from gets `app/quitRequested
//! {seq, unsaved, tasks}`, answers `app/quitAck {seq}` at once, and shows the question; its
//! answer is `app/quit`. A page that does not acknowledge in time is broken or gone, and the
//! application quits anyway, so a failing page never traps the user.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use devforge_base::Result;
use devforge_protocol::Router;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::projects::Shell;
use crate::sessions::{Windows, from_value};
use crate::settings::{CONFIRM_QUIT, SettingsService};

/// Sent to the page that should ask whether to quit.
pub const REQUESTED: &str = "app/quitRequested";

/// How long a page has to acknowledge a quit request.
pub const ACK_TIMEOUT: Duration = Duration::from_millis(1500);

/// What quitting now would drop.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pending {
    /// Documents with unsaved changes.
    pub unsaved: usize,
    /// Background tasks still queued or running.
    pub tasks: usize,
}

type PendingFn = dyn Fn() -> Pending + Send + Sync;
type SaveAllFn = dyn Fn() -> Result<usize> + Send + Sync;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AckParams {
    seq: u64,
}

/// The user's answer to the quit question.
#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Answer {
    /// Turns the question off for later quits.
    pub dont_ask_again: bool,
    /// Saves every document with unsaved changes first.
    pub save_all: bool,
}

pub struct QuitGuard {
    shell: Arc<dyn Shell>,
    windows: Arc<Windows>,
    settings: Arc<SettingsService>,
    pending: Box<PendingFn>,
    save_all: Box<SaveAllFn>,
    ack_timeout: Duration,
    /// Set once the user (or a timeout) agreed; every later request passes.
    confirmed: AtomicBool,
    requested: AtomicU64,
    acked: Arc<AtomicU64>,
}

impl std::fmt::Debug for QuitGuard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("QuitGuard")
            .field("confirmed", &self.confirmed)
            .field("requested", &self.requested)
            .finish_non_exhaustive()
    }
}

impl QuitGuard {
    pub fn new(
        shell: Arc<dyn Shell>,
        windows: Arc<Windows>,
        settings: Arc<SettingsService>,
        pending: impl Fn() -> Pending + Send + Sync + 'static,
        save_all: impl Fn() -> Result<usize> + Send + Sync + 'static,
    ) -> Self {
        Self {
            shell,
            windows,
            settings,
            pending: Box::new(pending),
            save_all: Box::new(save_all),
            ack_timeout: ACK_TIMEOUT,
            confirmed: AtomicBool::new(false),
            requested: AtomicU64::new(0),
            acked: Arc::new(AtomicU64::new(0)),
        }
    }

    /// The same guard waiting `timeout` for pages to acknowledge.
    pub fn with_ack_timeout(mut self, timeout: Duration) -> Self {
        self.ack_timeout = timeout;
        self
    }

    /// Whether the application may quit now. If not, the page of `window` was asked and the
    /// answer quits through the shell later.
    pub fn request(&self, window: &str) -> bool {
        if self.confirmed.load(Ordering::SeqCst) {
            return true;
        }
        let pending = (self.pending)();
        let confirm = self
            .settings
            .settings()
            .get(CONFIRM_QUIT)
            .and_then(|value| value.as_bool())
            .unwrap_or(true);
        // Unsaved changes are lost on quit, so they are always asked about.
        if !confirm && pending.unsaved == 0 {
            return true;
        }
        let seq = self.requested.fetch_add(1, Ordering::SeqCst) + 1;
        let params = json!({ "seq": seq, "unsaved": pending.unsaved, "tasks": pending.tasks });
        if !self.windows.notify(window, REQUESTED, params) {
            return true;
        }
        let (acked, shell, timeout) = (
            Arc::clone(&self.acked),
            Arc::clone(&self.shell),
            self.ack_timeout,
        );
        std::thread::spawn(move || {
            std::thread::sleep(timeout);
            if acked.load(Ordering::SeqCst) < seq {
                tracing::warn!(seq, "no page answered the quit request; quitting");
                shell.quit();
            }
        });
        false
    }

    /// Asks if needed, then quits; for the Quit action.
    pub fn quit(&self, window: &str) {
        if self.request(window) {
            self.confirm_and_quit();
        }
    }

    fn confirm_and_quit(&self) {
        self.confirmed.store(true, Ordering::SeqCst);
        self.shell.quit();
    }

    /// The page of request `seq` took it over.
    pub fn ack(&self, seq: u64) {
        self.acked.fetch_max(seq, Ordering::SeqCst);
    }

    /// Quits as the user answered; nothing happens if saving fails.
    pub fn answer(&self, answer: Answer) -> Result<()> {
        if answer.save_all {
            (self.save_all)()?;
        }
        if answer.dont_ask_again {
            self.settings.set(CONFIRM_QUIT, Value::Bool(false))?;
        }
        self.confirm_and_quit();
        Ok(())
    }

    pub fn serve(self: &Arc<Self>, router: &mut Router) -> Result<()> {
        let guard = Arc::clone(self);
        router.request("app/quitAck", move |params, _context| {
            let params: AckParams = from_value(params)?;
            guard.ack(params.seq);
            Ok(Value::Null)
        })?;
        let guard = Arc::clone(self);
        router.request("app/quit", move |params, _context| {
            guard.answer(from_value(params)?)?;
            Ok(Value::Null)
        })?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "quit_test.rs"]
mod tests;
