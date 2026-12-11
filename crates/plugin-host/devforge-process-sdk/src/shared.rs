//! A plugin that takes several calls at a time, and the adapter that serves a [`Plugin`], which
//! takes one at a time, the same way.

use std::sync::{Mutex, MutexGuard};

use devforge_base::{Error, Result};
use serde_json::Value;

use crate::context::Cx;
use crate::serve::{PageRequest, Plugin, Reply, ServiceCall, UiCaller};

/// What a process plugin does when calls may arrive at the same time, each on a thread of its
/// own; events arrive one at a time, in order.
pub(crate) trait SharedPlugin: Send + Sync + 'static {
    fn activate(&self, _cx: &Cx) -> Result<()> {
        Ok(())
    }

    fn deactivate(&self, _cx: &Cx) -> Result<()> {
        Ok(())
    }

    fn command(&self, _cx: &Cx, id: &str, _args: Value) -> Result<Value> {
        Err(Error::new("plugin.command.unsupported").with("command", id))
    }

    fn event(&self, _cx: &Cx, _topic: &str, _event: Value) {}

    fn ui_request(
        &self,
        _cx: &Cx,
        _caller: &UiCaller,
        method: &str,
        _params: Value,
    ) -> Result<Value> {
        Err(Error::new("plugin.ui-request.unsupported").with("method", method))
    }

    fn view_page(
        &self,
        _cx: &Cx,
        _caller: &UiCaller,
        provider: &str,
        _request: PageRequest,
    ) -> Result<Value> {
        Err(Error::new("plugin.view-provider.unsupported").with("provider", provider))
    }

    fn call_extension(
        &self,
        _cx: &Cx,
        implementation: &str,
        method: &str,
        _args: Value,
    ) -> Result<Value> {
        Err(Error::new("plugin.extension.unsupported")
            .with("implementation", implementation)
            .with("method", method))
    }

    fn call_service(&self, _cx: &Cx, call: ServiceCall, reply: Reply) {
        reply.send(Err(Error::new("plugin.service.unsupported")
            .with("implementation", call.implementation)
            .with("method", call.method)));
    }
}

/// A [`Plugin`] behind a lock: served on one thread, it sees its calls in order, as it expects.
pub(crate) struct Locked<P>(Mutex<P>);

impl<P> Locked<P> {
    pub(crate) fn new(plugin: P) -> Self {
        Self(Mutex::new(plugin))
    }

    fn plugin(&self) -> MutexGuard<'_, P> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }
}

impl<P: Plugin> SharedPlugin for Locked<P> {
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
