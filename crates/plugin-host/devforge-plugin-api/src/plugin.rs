//! The plugin trait and the catalog of plugins compiled into this build.

use std::any::Any;
use std::sync::Arc;

use devforge_base::{Error, PluginId, Result};
use devforge_core::ProjectHandle;
use devforge_plugin_manifest::Manifest;

use crate::context::PluginContext;

/// A native plugin. Every method runs on the caller's thread; long work goes through tasks.
pub trait Plugin: Send + Sync {
    /// Called once when an activation event fires. Everything registered through `context`
    /// is released automatically when the plugin is deactivated.
    fn activate(&self, context: &PluginContext) -> Result<()>;

    /// Called before the plugin scope is disposed, for work that needs an orderly goodbye.
    fn deactivate(&self, _context: &PluginContext) -> Result<()> {
        Ok(())
    }

    /// The implementation named by a manifest extension's or service's `impl`.
    fn implementation(&self, _name: &str) -> Option<Arc<dyn Any + Send + Sync>> {
        None
    }

    fn project_opened(
        &self,
        _context: &PluginContext,
        _project: &Arc<ProjectHandle>,
    ) -> Result<()> {
        Ok(())
    }

    fn project_closing(&self, _context: &PluginContext, _project: &Arc<ProjectHandle>) {}
}

/// A plugin compiled into this build.
#[derive(Clone, Copy)]
pub struct NativePluginDescriptor {
    /// The plugin's `plugin.toml`, usually `include_str!`.
    pub manifest: &'static str,
    pub create: fn() -> Box<dyn Plugin>,
}

impl std::fmt::Debug for NativePluginDescriptor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NativePluginDescriptor")
            .finish_non_exhaustive()
    }
}

/// Native plugins available to the plugin manager, with parsed manifests.
#[derive(Debug, Default)]
pub struct NativeCatalog {
    entries: Vec<(Arc<Manifest>, NativePluginDescriptor)>,
}

impl NativeCatalog {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a plugin. Its manifest must parse, declare the native runtime and use a new id.
    pub fn add(&mut self, descriptor: NativePluginDescriptor) -> Result<&Arc<Manifest>> {
        let manifest = Manifest::parse(descriptor.manifest)?;
        if manifest.plugin.runtime != Some(devforge_plugin_manifest::Runtime::Native) {
            return Err(
                Error::new("plugin.native.wrong-runtime").with("plugin", manifest.id().as_str())
            );
        }
        if self.find(manifest.id()).is_some() {
            return Err(
                Error::new("plugin.already-registered").with("plugin", manifest.id().as_str())
            );
        }
        self.entries.push((Arc::new(manifest), descriptor));
        Ok(&self.entries.last().expect("just pushed").0)
    }

    pub fn find(&self, id: &PluginId) -> Option<(&Arc<Manifest>, &NativePluginDescriptor)> {
        self.entries
            .iter()
            .find(|(manifest, _)| manifest.id() == id)
            .map(|(manifest, descriptor)| (manifest, descriptor))
    }

    pub fn manifests(&self) -> impl Iterator<Item = &Arc<Manifest>> {
        self.entries.iter().map(|(manifest, _)| manifest)
    }
}
