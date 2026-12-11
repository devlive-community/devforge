//! What a plugin knows about the call it handles: which one it is and whether the IDE still
//! wants its answer.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Deref;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use devforge_base::{Error, Result};

use crate::jsonrpc::RpcId;
use crate::serve::Host;

/// One request of the IDE, from the moment it is read until it is answered.
#[derive(Debug)]
pub(crate) struct Call {
    id: RpcId,
    cancelled: AtomicBool,
}

impl Call {
    pub(crate) fn id(&self) -> &RpcId {
        &self.id
    }

    pub(crate) fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    pub(crate) fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }
}

/// The IDE's requests that are not answered yet, so that `$/cancelRequest` reaches them.
#[derive(Debug, Default)]
pub(crate) struct Open(Mutex<HashMap<RpcId, Arc<Call>>>);

impl Open {
    fn map(&self) -> MutexGuard<'_, HashMap<RpcId, Arc<Call>>> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// A request just read.
    pub(crate) fn begin(&self, id: RpcId) -> Arc<Call> {
        let call = Arc::new(Call {
            id: id.clone(),
            cancelled: AtomicBool::new(false),
        });
        self.map().insert(id, Arc::clone(&call));
        call
    }

    /// The IDE no longer wants the answer to `id`; unknown ids were answered already.
    pub(crate) fn cancel(&self, id: &RpcId) {
        if let Some(call) = self.map().get(id) {
            call.cancel();
        }
    }

    /// `call` is answered.
    pub(crate) fn end(&self, call: &Call) {
        let mut map = self.map();
        if map
            .get(call.id())
            .is_some_and(|open| std::ptr::eq(&**open, call))
        {
            map.remove(call.id());
        }
    }
}

thread_local! {
    /// The call this thread handles, if any.
    static CURRENT: RefCell<Option<Arc<Call>>> = const { RefCell::new(None) };
}

/// Marks the calling thread as handling `call` until dropped.
pub(crate) struct Handling(Option<Arc<Call>>);

impl Handling {
    pub(crate) fn start(call: Option<&Arc<Call>>) -> Self {
        Self(CURRENT.with(|current| current.replace(call.cloned())))
    }
}

impl Drop for Handling {
    fn drop(&mut self) {
        let before = self.0.take();
        CURRENT.with(|current| *current.borrow_mut() = before);
    }
}

/// Whether the call the calling thread handles was cancelled by the IDE.
pub(crate) fn current_cancelled() -> bool {
    CURRENT.with(|current| {
        current
            .borrow()
            .as_ref()
            .is_some_and(|call| call.is_cancelled())
    })
}

/// The context of one call to the plugin: the way back to the IDE ([`Host`], which it
/// dereferences to) and what the plugin may want to know about the call itself.
///
/// Events have no request behind them: their context is never cancelled and has no id.
pub struct Cx {
    host: Host,
    call: Option<Arc<Call>>,
}

impl std::fmt::Debug for Cx {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Cx")
            .field("id", &self.id())
            .field("cancelled", &self.cancelled())
            .finish_non_exhaustive()
    }
}

impl Cx {
    pub(crate) fn new(host: Host, call: Option<Arc<Call>>) -> Self {
        Self { host, call }
    }

    /// The id of the IDE's request; `None` for an event.
    pub fn id(&self) -> Option<&RpcId> {
        self.call.as_deref().map(Call::id)
    }

    /// Whether the IDE gave up on this call (it timed out, or the caller went away): the work
    /// may stop, as nobody reads its answer. While it is so, asking the IDE fails with
    /// [`Error::cancelled`].
    pub fn cancelled(&self) -> bool {
        self.call.as_deref().is_some_and(Call::is_cancelled)
    }

    /// `Err(`[`Error::cancelled`]`)` once [`Self::cancelled`]: `cx.check()?` in a long loop.
    pub fn check(&self) -> Result<()> {
        if self.cancelled() {
            Err(Error::cancelled())
        } else {
            Ok(())
        }
    }

    /// The way back to the IDE, also for other threads (clone it).
    pub fn host(&self) -> &Host {
        &self.host
    }
}

impl Deref for Cx {
    type Target = Host;

    fn deref(&self) -> &Host {
        &self.host
    }
}
