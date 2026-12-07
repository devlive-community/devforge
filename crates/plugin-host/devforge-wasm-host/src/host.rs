//! Import implementations: thin adapters from the generated traits to [`HostApi`].

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use devforge_base::{Error, PluginId, Result};
use serde_json::Value;
use wasmtime::component::{Resource, ResourceTable};
use wasmtime_wasi::{WasiCtx, WasiCtxView, WasiView};

use crate::api::{HostApi, LogLevel};
use crate::bindings::devforge::platform::{
    bus, commands, entitlements, http, logging, notifications, process, secrets, settings, tasks,
    types, vfs, workspace,
};
use crate::bindings::{from_wit, to_wit};
use crate::limits::Limiter;
use crate::permission::Guard;
use devforge_plugin_manifest::Access;

/// Child processes are created through [`HostApi::run_process`] only; streaming children are
/// not offered yet.
#[derive(Debug)]
pub struct ChildProcess;

/// Per-plugin store data.
pub(crate) struct HostState {
    pub plugin: PluginId,
    pub api: Arc<dyn HostApi>,
    /// Set when the current call is cancelled.
    pub cancelled: Arc<AtomicBool>,
    pub wasi: WasiCtx,
    pub table: ResourceTable,
    pub limiter: Limiter,
    pub guard: Guard,
}

impl WasiView for HostState {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.wasi,
            table: &mut self.table,
        }
    }
}

type WitResult<T> = std::result::Result<T, types::Error>;

fn json(text: &str) -> Result<Value> {
    serde_json::from_str(text)
        .map_err(|err| Error::new("plugin.api.invalid-json").with("reason", err.to_string()))
}

fn wit<T>(result: Result<T>) -> WitResult<T> {
    result.map_err(|error| to_wit(&error))
}

fn json_text(value: &Value) -> String {
    value.to_string()
}

impl HostState {
    fn fs(&self, path: &str, access: Access) -> devforge_base::Result<()> {
        self.guard.fs(&*self.api, &self.plugin, path, access)
    }
}

impl types::Host for HostState {}

impl logging::Host for HostState {
    fn log(&mut self, level: logging::Level, message: String) {
        let level = match level {
            logging::Level::Trace => LogLevel::Trace,
            logging::Level::Debug => LogLevel::Debug,
            logging::Level::Info => LogLevel::Info,
            logging::Level::Warn => LogLevel::Warn,
            logging::Level::Error => LogLevel::Error,
        };
        self.api.log(&self.plugin, level, &message);
    }
}

impl settings::Host for HostState {
    fn get(&mut self, key: String) -> Option<String> {
        self.api
            .setting(&self.plugin, &key)
            .map(|value| json_text(&value))
    }

    fn set(&mut self, key: String, value: Option<String>, project: Option<u32>) -> WitResult<()> {
        let value = self
            .guard
            .set_setting(&self.plugin, &key)
            .and_then(|()| value.as_deref().map(json).transpose());
        wit(value.and_then(|value| self.api.set_setting(&self.plugin, &key, value, project)))
    }
}

impl commands::Host for HostState {
    fn execute(&mut self, id: String, args: String) -> WitResult<String> {
        wit(json(&args)
            .and_then(|args| self.api.execute_command(&self.plugin, &id, args))
            .map(|value| json_text(&value)))
    }
}

impl notifications::Host for HostState {
    fn notify(&mut self, notification: notifications::Notification) {
        // Nothing to return to the plugin: a refused notification is only logged.
        if self.guard.notifications(&self.plugin).is_ok() {
            self.api.notify(&self.plugin, notification);
        }
    }
}

impl tasks::Host for HostState {
    fn progress(&mut self, fraction: Option<f32>, message: Option<String>) {
        self.api.progress(&self.plugin, fraction, message);
    }

    fn log(&mut self, line: String) {
        self.api.task_log(&self.plugin, &line);
    }

    fn is_cancelled(&mut self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }
}

impl vfs::Host for HostState {
    fn read(&mut self, path: String) -> WitResult<Vec<u8>> {
        wit(self
            .fs(&path, Access::Read)
            .and_then(|()| self.api.read_file(&self.plugin, &path)))
    }

    fn read_text(&mut self, path: String) -> WitResult<String> {
        wit(self
            .fs(&path, Access::Read)
            .and_then(|()| self.api.read_file(&self.plugin, &path))
            .and_then(|bytes| {
                String::from_utf8(bytes)
                    .map_err(|_| Error::new("vfs.not-utf8").with("path", &*path))
            }))
    }

    fn stat(&mut self, path: String) -> WitResult<vfs::Metadata> {
        wit(self
            .fs(&path, Access::Read)
            .and_then(|()| self.api.stat(&self.plugin, &path)))
    }

    fn list_dir(&mut self, path: String) -> WitResult<Vec<String>> {
        wit(self
            .fs(&path, Access::Read)
            .and_then(|()| self.api.list_dir(&self.plugin, &path)))
    }

    fn write(&mut self, path: String, bytes: Vec<u8>) -> WitResult<()> {
        wit(self
            .fs(&path, Access::ReadWrite)
            .and_then(|()| self.api.write_file(&self.plugin, &path, bytes)))
    }
}

impl workspace::Host for HostState {
    /// Without model access the plugin sees no projects.
    fn projects(&mut self) -> Vec<workspace::Project> {
        if self.guard.workspace(&self.plugin, false).is_err() {
            return Vec::new();
        }
        self.api.projects(&self.plugin)
    }

    fn model(&mut self, project: u32) -> WitResult<String> {
        wit(self
            .guard
            .workspace(&self.plugin, false)
            .and_then(|()| self.api.project_model(&self.plugin, project))
            .map(|v| json_text(&v)))
    }

    fn update_model(&mut self, project: u32, changes: String) -> WitResult<String> {
        wit(self
            .guard
            .workspace(&self.plugin, true)
            .and_then(|()| json(&changes))
            .and_then(|changes| {
                self.api
                    .update_project_model(&self.plugin, project, changes)
            })
            .map(|v| json_text(&v)))
    }
}

impl bus::Host for HostState {
    fn subscribe(&mut self, topic: String) -> WitResult<()> {
        wit(self.api.subscribe(&self.plugin, &topic))
    }

    fn unsubscribe(&mut self, topic: String) {
        self.api.unsubscribe(&self.plugin, &topic);
    }

    fn publish(&mut self, topic: String, event: String) -> WitResult<()> {
        wit(json(&event).and_then(|event| self.api.publish(&self.plugin, &topic, event)))
    }
}

impl process::HostChild for HostState {
    fn read_stdout(&mut self, _child: Resource<ChildProcess>) -> Option<Vec<u8>> {
        None
    }

    fn read_stderr(&mut self, _child: Resource<ChildProcess>) -> Option<Vec<u8>> {
        None
    }

    fn write_stdin(&mut self, _child: Resource<ChildProcess>, _bytes: Vec<u8>) -> WitResult<()> {
        Err(to_wit(
            &Error::new("plugin.api.unsupported").with("function", "process.child"),
        ))
    }

    fn wait(&mut self, _child: Resource<ChildProcess>) -> WitResult<Option<i32>> {
        Err(to_wit(
            &Error::new("plugin.api.unsupported").with("function", "process.child"),
        ))
    }

    fn kill(&mut self, _child: Resource<ChildProcess>) {}

    fn drop(&mut self, child: Resource<ChildProcess>) -> wasmtime::Result<()> {
        self.table.delete(child)?;
        Ok(())
    }
}

impl process::Host for HostState {
    fn run(&mut self, command: process::Command) -> WitResult<process::Output> {
        wit(self
            .guard
            .process(&*self.api, &self.plugin, &command)
            .and_then(|()| self.api.run_process(&self.plugin, command)))
    }

    fn spawn(&mut self, command: process::Command) -> WitResult<Resource<ChildProcess>> {
        wit(self
            .guard
            .process(&*self.api, &self.plugin, &command)
            .and_then(|()| {
                Err(Error::new("plugin.api.unsupported").with("function", "process.spawn"))
            }))
    }
}

impl http::Host for HostState {
    fn send(&mut self, request: http::Request) -> WitResult<http::Response> {
        wit(self
            .guard
            .http(&*self.api, &self.plugin, &request.url)
            .and_then(|()| self.api.http(&self.plugin, request)))
    }
}

impl secrets::Host for HostState {
    fn get(&mut self, name: String) -> WitResult<Option<String>> {
        wit(self
            .guard
            .secrets(&self.plugin)
            .and_then(|()| self.api.secret(&self.plugin, &name)))
    }

    fn set(&mut self, name: String, value: String) -> WitResult<()> {
        wit(self
            .guard
            .secrets(&self.plugin)
            .and_then(|()| self.api.set_secret(&self.plugin, &name, &value)))
    }

    fn delete(&mut self, name: String) -> WitResult<()> {
        wit(self
            .guard
            .secrets(&self.plugin)
            .and_then(|()| self.api.delete_secret(&self.plugin, &name)))
    }
}

impl entitlements::Host for HostState {
    fn current_edition(&mut self) -> entitlements::Edition {
        self.api.edition()
    }

    fn is_entitled(&mut self, feature: String) -> bool {
        self.api.is_entitled(&feature)
    }

    fn current_license(&mut self) -> entitlements::LicenseInfo {
        self.api.license()
    }
}

pub(crate) fn plugin_error(error: types::Error) -> Error {
    from_wit(error)
}
