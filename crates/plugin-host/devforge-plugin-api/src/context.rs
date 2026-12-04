//! What a plugin sees of the IDE. Every registration is tied to the plugin's scope, so
//! deactivating a plugin removes its commands, subscriptions and services.

use std::any::Any;
use std::path::PathBuf;
use std::sync::Arc;

use devforge_base::{PluginId, Result};
use devforge_core::{Application, ContextKeys};
use devforge_ext::{Extension, Scope, Topic};
use devforge_plugin_manifest::Manifest;
use serde_json::Value;

#[derive(Clone)]
pub struct PluginContext {
    pub manifest: Arc<Manifest>,
    pub app: Arc<Application>,
    /// Disposed when the plugin deactivates.
    pub scope: Arc<Scope>,
    /// Private directory for the plugin's own files.
    pub data_dir: PathBuf,
}

impl std::fmt::Debug for PluginContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PluginContext")
            .field("plugin", self.id())
            .finish_non_exhaustive()
    }
}

impl PluginContext {
    pub fn new(manifest: Arc<Manifest>, app: Arc<Application>, data_dir: PathBuf) -> Self {
        let scope = app.scope.child(&format!("plugin:{}", manifest.id()));
        Self {
            manifest,
            app,
            scope,
            data_dir,
        }
    }

    pub fn id(&self) -> &PluginId {
        self.manifest.id()
    }

    /// Registers a command owned by this plugin, optionally enabled by a when expression.
    pub fn register_command(
        &self,
        id: &str,
        enablement: Option<&str>,
        handler: impl Fn(&dyn ContextKeys, Value) -> Result<Value> + Send + Sync + 'static,
    ) -> Result<()> {
        self.app
            .commands
            .register(id, self.id(), &self.scope, enablement, handler)
    }

    pub fn subscribe<E: Any + Send + Sync>(
        &self,
        topic: &Topic<E>,
        handler: impl Fn(&E) + Send + Sync + 'static,
    ) -> Result<()> {
        self.app.bus.subscribe(topic, &self.scope, handler)
    }

    pub fn publish<E: Any + Send + Sync>(&self, topic: &Topic<E>, event: &E) -> Result<()> {
        self.app.bus.publish(topic, event).map(|_| ())
    }

    /// Registers an application service implemented by this plugin.
    pub fn register_service<T, F>(&self, factory: F) -> Result<()>
    where
        T: Any + Send + Sync,
        F: Fn(&Arc<devforge_ext::ServiceContainer>) -> Result<T> + Send + Sync + 'static,
    {
        self.app.services.register(self.id(), &self.scope, factory)
    }

    /// Contributes a code extension to `point`; it is removed when the plugin deactivates.
    pub fn register_extension<T: Any + Send + Sync>(
        &self,
        point: &str,
        id: Option<&str>,
        value: T,
    ) -> Result<()> {
        let mut extension = Extension::instance(self.id().clone(), value);
        if let Some(id) = id {
            extension = extension.with_id(id);
        }
        self.app.extensions.register(point, extension)?;
        let registry = Arc::clone(&self.app.extensions);
        let plugin = self.id().clone();
        let point = point.to_string();
        let ext_id = id.map(str::to_string);
        self.scope.on_dispose("extension", move || {
            registry.unregister_extension(&point, &plugin, ext_id.as_deref());
        });
        Ok(())
    }
}

#[cfg(test)]
#[path = "context_test.rs"]
mod tests;
