//! Commands: named operations that actions, keybindings, menus, the protocol and other plugins
//! invoke by id. Presentation (titles, icons, menu placement) is declared in plugin manifests;
//! this registry holds the executable side.

use std::collections::BTreeMap;
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, RwLock};

use devforge_base::{Error, PluginId, Result};
use devforge_ext::Scope;
use serde_json::Value;

use crate::when::{ContextKeys, WhenExpr};

pub type CommandHandler = Arc<dyn Fn(&dyn ContextKeys, Value) -> Result<Value> + Send + Sync>;

#[derive(Debug, Clone, PartialEq)]
pub struct CommandInfo {
    pub id: String,
    pub plugin: PluginId,
    pub enablement: Option<WhenExpr>,
}

#[derive(Clone)]
struct Entry {
    info: CommandInfo,
    handler: CommandHandler,
}

/// Told of every command that runs: its id and the plugin that registered it.
pub type CommandObserver = Arc<dyn Fn(&str, &PluginId) + Send + Sync>;

#[derive(Default)]
pub struct CommandRegistry {
    commands: RwLock<BTreeMap<String, Entry>>,
    observer: RwLock<Option<CommandObserver>>,
}

impl fmt::Debug for CommandRegistry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CommandRegistry").finish_non_exhaustive()
    }
}

impl CommandRegistry {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// Registers `id` until `scope` is disposed. `enablement` is a `when` expression; the
    /// command can only run while it holds.
    pub fn register(
        self: &Arc<Self>,
        id: &str,
        plugin: &PluginId,
        scope: &Scope,
        enablement: Option<&str>,
        handler: impl Fn(&dyn ContextKeys, Value) -> Result<Value> + Send + Sync + 'static,
    ) -> Result<()> {
        let enablement = enablement.map(WhenExpr::parse).transpose()?;
        {
            let mut commands = self.commands.write().unwrap_or_else(|p| p.into_inner());
            if let Some(existing) = commands.get(id) {
                return Err(Error::new("command.duplicate")
                    .with("command", id)
                    .with("owner", existing.info.plugin.as_str()));
            }
            commands.insert(
                id.to_string(),
                Entry {
                    info: CommandInfo {
                        id: id.to_string(),
                        plugin: plugin.clone(),
                        enablement,
                    },
                    handler: Arc::new(handler),
                },
            );
        }
        let weak = Arc::downgrade(self);
        let owned_id = id.to_string();
        scope.on_dispose(id, move || {
            if let Some(registry) = weak.upgrade() {
                registry
                    .commands
                    .write()
                    .unwrap_or_else(|p| p.into_inner())
                    .remove(&owned_id);
            }
        });
        Ok(())
    }

    pub fn info(&self, id: &str) -> Option<CommandInfo> {
        self.read_entry(id).map(|entry| entry.info)
    }

    pub fn ids(&self) -> Vec<String> {
        self.commands
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .keys()
            .cloned()
            .collect()
    }

    fn read_entry(&self, id: &str) -> Option<Entry> {
        self.commands
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .get(id)
            .cloned()
    }

    pub fn is_enabled(&self, id: &str, context: &dyn ContextKeys) -> bool {
        self.read_entry(id).is_some_and(|entry| {
            entry
                .info
                .enablement
                .as_ref()
                .is_none_or(|when| when.evaluate(context))
        })
    }

    /// Tells `observer` of every command run from now on (replacing an earlier one).
    pub fn observe(&self, observer: CommandObserver) {
        *self.observer.write().unwrap_or_else(|p| p.into_inner()) = Some(observer);
    }

    /// Runs a command. Handler panics become `command.panicked` errors.
    pub fn execute(&self, id: &str, context: &dyn ContextKeys, args: Value) -> Result<Value> {
        let entry = self
            .read_entry(id)
            .ok_or_else(|| Error::new("command.not-found").with("command", id))?;
        if let Some(when) = &entry.info.enablement
            && !when.evaluate(context)
        {
            return Err(Error::new("command.disabled").with("command", id));
        }
        let observer = self
            .observer
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        if let Some(observer) = observer {
            observer(id, &entry.info.plugin);
        }
        match catch_unwind(AssertUnwindSafe(|| (entry.handler)(context, args))) {
            Ok(result) => result,
            Err(_) => {
                tracing::error!(command = id, plugin = %entry.info.plugin, "command panicked");
                Err(Error::new("command.panicked")
                    .with("command", id)
                    .with("plugin", entry.info.plugin.as_str()))
            }
        }
    }
}

#[cfg(test)]
#[path = "commands_test.rs"]
mod tests;
