//! Choosing the loader by the runtime a plugin declares.

use std::collections::BTreeMap;
use std::sync::Arc;

use devforge_base::{Error, Result};
use devforge_ext::Scope;
use devforge_plugin_manifest::Runtime;

use crate::lifecycle::{PluginInstance, PluginLoader};
use crate::registry::PluginRecord;

fn key(runtime: Runtime) -> &'static str {
    match runtime {
        Runtime::Native => "native",
        Runtime::Wasm => "wasm",
        Runtime::Process => "process",
    }
}

/// A [`PluginLoader`] that hands each plugin to the loader of its runtime.
#[derive(Default)]
pub struct RuntimeLoaders {
    loaders: BTreeMap<&'static str, Arc<dyn PluginLoader>>,
}

impl std::fmt::Debug for RuntimeLoaders {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_set().entries(self.loaders.keys()).finish()
    }
}

impl RuntimeLoaders {
    pub fn new() -> Self {
        Self::default()
    }

    /// Loads plugins of `runtime` with `loader`, replacing an earlier one.
    #[must_use]
    pub fn with(mut self, runtime: Runtime, loader: Arc<dyn PluginLoader>) -> Self {
        self.loaders.insert(key(runtime), loader);
        self
    }
}

impl PluginLoader for RuntimeLoaders {
    fn load(&self, record: &PluginRecord, scope: &Arc<Scope>) -> Result<Arc<dyn PluginInstance>> {
        let Some(runtime) = record.manifest.plugin.runtime else {
            return Err(Error::new("plugin.runtime.none").with("plugin", record.id().as_str()));
        };
        self.loaders
            .get(key(runtime))
            .ok_or_else(|| {
                Error::new("plugin.runtime.unavailable")
                    .with("plugin", record.id().as_str())
                    .with("runtime", key(runtime))
            })?
            .load(record, scope)
    }
}

#[cfg(test)]
#[path = "runtimes_test.rs"]
mod tests;
