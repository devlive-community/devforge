//! Plugins that take one call at a time.

use std::sync::{Mutex, MutexGuard};

use devforge_base::{Error, Result};
use serde_json::Value;

use crate::context::Cx;
use crate::serve::{PageRequest, Plugin, Reply, ServiceCall, UiCaller};

/// A process plugin that takes one call or event at a time, in the order the IDE sent them, and
/// so may keep its state in `&mut self`; served by [`serve_serial`](crate::serve_serial). Each
/// call gets a [`Cx`]: the way back to the IDE, and whether the IDE still wants the answer.
///
/// While it waits for the IDE it takes no other call: a call the IDE needs answered first
/// waits until the request times out.
pub trait SerialPlugin: Send + 'static {
    fn activate(&mut self, _cx: &Cx) -> Result<()> {
        Ok(())
    }

    fn deactivate(&mut self, _cx: &Cx) -> Result<()> {
        Ok(())
    }

    /// Runs a command the plugin contributes.
    fn command(&mut self, _cx: &Cx, id: &str, _args: Value) -> Result<Value> {
        Err(Error::new("plugin.command.unsupported").with("command", id))
    }

    /// An event of the IDE, such as `platform.window.closed` (`{window}`).
    fn event(&mut self, _cx: &Cx, _topic: &str, _event: Value) {}

    /// A call from one of the plugin's own UI modules.
    fn ui_request(
        &mut self,
        _cx: &Cx,
        _caller: &UiCaller,
        method: &str,
        _params: Value,
    ) -> Result<Value> {
        Err(Error::new("plugin.ui-request.unsupported").with("method", method))
    }

    /// One page of the data `provider` for the plugin's declarative view in `caller`'s window:
    /// `{items, total}`, tree items saying `hasChildren`.
    fn view_page(
        &mut self,
        _cx: &Cx,
        _caller: &UiCaller,
        provider: &str,
        _request: PageRequest,
    ) -> Result<Value> {
        Err(Error::new("plugin.view-provider.unsupported").with("provider", provider))
    }

    /// A call to an extension the plugin contributes with `impl = "<implementation>"`, made by
    /// the plugin owning the extension point (see [`Host::call_extension`](crate::Host::call_extension)).
    fn call_extension(
        &mut self,
        _cx: &Cx,
        implementation: &str,
        method: &str,
        _args: Value,
    ) -> Result<Value> {
        Err(Error::new("plugin.extension.unsupported")
            .with("implementation", implementation)
            .with("method", method))
    }

    /// A call to a service the plugin declares (`[[services]]` with `impl =
    /// "<implementation>"`), made by a plugin that depends on it (see [`Host::call_service`](crate::Host::call_service)).
    /// A service may take long: answer through `reply`, later and from another thread, so
    /// the plugin keeps serving meanwhile; [`Reply::cancelled`] says when the caller gave up.
    fn call_service(&mut self, _cx: &Cx, call: ServiceCall, reply: Reply) {
        reply.send(Err(Error::new("plugin.service.unsupported")
            .with("implementation", call.implementation)
            .with("method", call.method)));
    }
}

/// A [`SerialPlugin`] behind a lock, served as a [`Plugin`] on one thread: it sees its calls in
/// order, as it expects.
pub(crate) struct Locked<P>(Mutex<P>);

impl<P> Locked<P> {
    pub(crate) fn new(plugin: P) -> Self {
        Self(Mutex::new(plugin))
    }

    fn plugin(&self) -> MutexGuard<'_, P> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }
}

impl<P: SerialPlugin> Plugin for Locked<P> {
    fn activate(&self, cx: &Cx) -> Result<()> {
        self.plugin().activate(cx)
    }

    fn deactivate(&self, cx: &Cx) -> Result<()> {
        self.plugin().deactivate(cx)
    }

    fn command(&self, cx: &Cx, id: &str, args: Value) -> Result<Value> {
        self.plugin().command(cx, id, args)
    }

    fn event(&self, cx: &Cx, topic: &str, event: Value) {
        self.plugin().event(cx, topic, event);
    }

    fn ui_request(&self, cx: &Cx, caller: &UiCaller, method: &str, params: Value) -> Result<Value> {
        self.plugin().ui_request(cx, caller, method, params)
    }

    fn view_page(
        &self,
        cx: &Cx,
        caller: &UiCaller,
        provider: &str,
        request: PageRequest,
    ) -> Result<Value> {
        self.plugin().view_page(cx, caller, provider, request)
    }

    fn call_extension(
        &self,
        cx: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        self.plugin()
            .call_extension(cx, implementation, method, args)
    }

    fn call_service(&self, cx: &Cx, call: ServiceCall, reply: Reply) {
        self.plugin().call_service(cx, call, reply);
    }
}
