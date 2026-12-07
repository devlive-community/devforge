//! What the host offers plugins. Every method receives the calling plugin's id; the plugin
//! manager implements this on the platform services. Capability checks happen before a call
//! reaches this trait. Defaults refuse with `plugin.api.unsupported` so a partial host stays
//! safe.

use devforge_base::{Error, PluginId, Result};
use devforge_plugin_manifest::FsScope;
use devforge_vfs::VfsPath;
use serde_json::Value;

use crate::bindings::wit;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLevel {
    Trace,
    Debug,
    Info,
    Warn,
    Error,
}

fn unsupported(function: &str) -> Error {
    Error::new("plugin.api.unsupported").with("function", function)
}

pub trait HostApi: Send + Sync {
    /// Roots a granted fs scope maps to for `plugin` right now, e.g. the open project roots
    /// for [`FsScope::Project`]. No roots means the scope reaches nothing.
    fn fs_roots(&self, _plugin: &PluginId, _scope: &FsScope) -> Vec<VfsPath> {
        Vec::new()
    }

    fn log(&self, plugin: &PluginId, level: LogLevel, message: &str) {
        match level {
            LogLevel::Trace => tracing::trace!(plugin = %plugin, "{message}"),
            LogLevel::Debug => tracing::debug!(plugin = %plugin, "{message}"),
            LogLevel::Info => tracing::info!(plugin = %plugin, "{message}"),
            LogLevel::Warn => tracing::warn!(plugin = %plugin, "{message}"),
            LogLevel::Error => tracing::error!(plugin = %plugin, "{message}"),
        }
    }

    fn setting(&self, _plugin: &PluginId, _key: &str) -> Option<Value> {
        None
    }

    fn set_setting(
        &self,
        _plugin: &PluginId,
        _key: &str,
        _value: Option<Value>,
        _project: Option<u32>,
    ) -> Result<()> {
        Err(unsupported("settings.set"))
    }

    fn execute_command(&self, _plugin: &PluginId, _id: &str, _args: Value) -> Result<Value> {
        Err(unsupported("commands.execute"))
    }

    fn notify(&self, _plugin: &PluginId, _notification: wit::Notification) {}

    /// Progress of the plugin's current call.
    fn progress(&self, _plugin: &PluginId, _fraction: Option<f32>, _message: Option<String>) {}

    fn task_log(&self, _plugin: &PluginId, _line: &str) {}

    fn read_file(&self, _plugin: &PluginId, _path: &str) -> Result<Vec<u8>> {
        Err(unsupported("vfs.read"))
    }

    fn stat(&self, _plugin: &PluginId, _path: &str) -> Result<wit::Metadata> {
        Err(unsupported("vfs.stat"))
    }

    fn list_dir(&self, _plugin: &PluginId, _path: &str) -> Result<Vec<String>> {
        Err(unsupported("vfs.list-dir"))
    }

    fn write_file(&self, _plugin: &PluginId, _path: &str, _bytes: Vec<u8>) -> Result<()> {
        Err(unsupported("vfs.write"))
    }

    fn projects(&self, _plugin: &PluginId) -> Vec<wit::Project> {
        Vec::new()
    }

    fn project_model(&self, _plugin: &PluginId, _project: u32) -> Result<Value> {
        Err(unsupported("workspace.model"))
    }

    fn update_project_model(
        &self,
        _plugin: &PluginId,
        _project: u32,
        _changes: Value,
    ) -> Result<Value> {
        Err(unsupported("workspace.update-model"))
    }

    fn subscribe(&self, _plugin: &PluginId, _topic: &str) -> Result<()> {
        Err(unsupported("bus.subscribe"))
    }

    fn unsubscribe(&self, _plugin: &PluginId, _topic: &str) {}

    fn publish(&self, _plugin: &PluginId, _topic: &str, _event: Value) -> Result<()> {
        Err(unsupported("bus.publish"))
    }

    fn run_process(
        &self,
        _plugin: &PluginId,
        _command: wit::ProcessCommand,
    ) -> Result<wit::ProcessOutput> {
        Err(unsupported("process.run"))
    }

    /// Only the request's own host was checked: an implementation must not follow redirects
    /// to other hosts.
    fn http(&self, _plugin: &PluginId, _request: wit::HttpRequest) -> Result<wit::HttpResponse> {
        Err(unsupported("http.send"))
    }

    fn secret(&self, _plugin: &PluginId, _name: &str) -> Result<Option<String>> {
        Err(unsupported("secrets.get"))
    }

    fn set_secret(&self, _plugin: &PluginId, _name: &str, _value: &str) -> Result<()> {
        Err(unsupported("secrets.set"))
    }

    fn delete_secret(&self, _plugin: &PluginId, _name: &str) -> Result<()> {
        Err(unsupported("secrets.delete"))
    }

    fn edition(&self) -> wit::Edition {
        wit::Edition::Community
    }

    fn is_entitled(&self, _feature: &str) -> bool {
        false
    }

    fn license(&self) -> wit::LicenseInfo {
        wit::LicenseInfo {
            edition: self.edition(),
            licensee: None,
            expires_ms: None,
        }
    }
}

/// A host offering nothing beyond logging; useful for tests and for verifying packages.
#[derive(Debug, Default, Clone, Copy)]
pub struct Unsupported;

impl HostApi for Unsupported {}
