//! Loading process plugins for the plugin manager.
//!
//! Each plugin runs under a [`Supervisor`]. A crash is reported to the [`FailureRelay`] and the
//! process restarted with backoff; when the supervisor gives up the plugin is reported as a
//! fatal failure and quarantined. A restarted process is activated again before its first
//! call; it starts without the old process's state.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use devforge_base::{Error, PluginId, Result};
use devforge_ext::Scope;
use devforge_plugin_manager::{FailureRelay, PluginInstance, PluginLoader, PluginRecord};
use serde_json::Value;

use crate::connection::{HostHandler, ProcessPlugin};
use crate::launch::LaunchSpec;
use crate::restart::RestartPolicy;
use crate::supervisor::{Supervisor, SupervisorEvent};

/// Starts process plugins. One per application, shared by all of them.
pub struct ProcessLoader {
    host: Arc<dyn HostHandler>,
    policy: RestartPolicy,
    data_root: Option<PathBuf>,
    cache_root: Option<PathBuf>,
    failures: Option<Arc<FailureRelay>>,
}

impl std::fmt::Debug for ProcessLoader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProcessLoader")
            .field("policy", &self.policy)
            .finish_non_exhaustive()
    }
}

impl ProcessLoader {
    /// Plugins call back into the IDE through `host`.
    pub fn new(host: Arc<dyn HostHandler>) -> Self {
        Self {
            host,
            policy: RestartPolicy::default(),
            data_root: None,
            cache_root: None,
            failures: None,
        }
    }

    #[must_use]
    pub fn with_policy(mut self, policy: RestartPolicy) -> Self {
        self.policy = policy;
        self
    }

    /// Each plugin gets `<root>/<plugin id>` as its private data directory.
    #[must_use]
    pub fn with_data_root(mut self, root: PathBuf) -> Self {
        self.data_root = Some(root);
        self
    }

    /// Each plugin gets `<root>/<plugin id>` as its cache directory, for what it can make
    /// again.
    #[must_use]
    pub fn with_cache_root(mut self, root: PathBuf) -> Self {
        self.cache_root = Some(root);
        self
    }

    /// Where crashes and given-up plugins are reported.
    #[must_use]
    pub fn with_failures(mut self, relay: Arc<FailureRelay>) -> Self {
        self.failures = Some(relay);
        self
    }
}

fn report(relay: Option<&Arc<FailureRelay>>, plugin: &PluginId, event: &SupervisorEvent) {
    let Some(relay) = relay else {
        return;
    };
    match event {
        SupervisorEvent::Crashed { exit_code, stderr } => {
            let mut problem = Error::new("process.crashed").with("plugin", plugin.as_str());
            if let Some(code) = exit_code {
                problem = problem.with("exitCode", i64::from(*code));
            }
            if let Some(last) = stderr.last() {
                problem = problem.with("stderr", &**last);
            }
            relay.report(plugin, problem, false);
        }
        SupervisorEvent::GaveUp { crashes } => relay.report(
            plugin,
            Error::new("process.restart.exhausted")
                .with("plugin", plugin.as_str())
                .with("crashes", *crashes),
            true,
        ),
        _ => {}
    }
}

impl PluginLoader for ProcessLoader {
    fn load(&self, record: &PluginRecord, scope: &Arc<Scope>) -> Result<Arc<dyn PluginInstance>> {
        let mut spec = LaunchSpec::from_manifest(&record.manifest, &record.location)?;
        if let Some(root) = &self.data_root {
            spec.data_dir = Some(root.join(record.id().as_str()));
        }
        if let Some(root) = &self.cache_root {
            spec.cache_dir = Some(root.join(record.id().as_str()));
        }
        let relay = self.failures.clone();
        let supervisor = Supervisor::start(
            spec,
            Arc::clone(&self.host),
            self.policy,
            move |plugin, event| report(relay.as_ref(), plugin, event),
        )?;
        let instance = Arc::new(ProcessInstance {
            supervisor,
            activated: Mutex::new(None),
        });
        scope.track("process-instance", &instance);
        Ok(instance)
    }
}

struct ProcessInstance {
    supervisor: Supervisor,
    /// The process last activated, while the plugin is meant to be active. Held strongly so
    /// its address cannot be reused by the process that replaces it.
    activated: Mutex<Option<Arc<ProcessPlugin>>>,
}

impl ProcessInstance {
    fn activated(&self) -> MutexGuard<'_, Option<Arc<ProcessPlugin>>> {
        self.activated.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// The running process, activated first if it replaced the one that was.
    fn live(&self) -> Result<Arc<ProcessPlugin>> {
        let plugin = self.supervisor.plugin()?;
        let mut activated = self.activated();
        if let Some(previous) = &*activated
            && !Arc::ptr_eq(previous, &plugin)
        {
            plugin.activate()?;
            *activated = Some(Arc::clone(&plugin));
        }
        Ok(plugin)
    }
}

impl PluginInstance for ProcessInstance {
    fn activate(&self) -> Result<()> {
        let plugin = self.supervisor.plugin()?;
        plugin.activate()?;
        *self.activated() = Some(plugin);
        Ok(())
    }

    /// Deactivates and shuts the process down; the supervisor stops restarting it.
    fn deactivate(&self) -> Result<()> {
        let result = match self.activated().take() {
            Some(_) => self
                .supervisor
                .plugin()
                .and_then(|plugin| plugin.deactivate()),
            None => Ok(()),
        };
        self.supervisor.stop();
        result
    }

    fn export_state(&self) -> Result<Option<Value>> {
        self.live()?.export_state()
    }

    fn import_state(&self, state: &Value) -> Result<()> {
        self.live()?.import_state(state)
    }

    fn handle_command(&self, id: &str, args: &Value) -> Result<Value> {
        self.live()?.handle_command(id, args)
    }

    fn handle_event(&self, topic: &str, event: &Value) -> Result<()> {
        self.live()?.handle_event(topic, event)
    }

    fn handle_ui_request(&self, caller: &Value, method: &str, params: &Value) -> Result<Value> {
        self.live()?.ui_request(caller, method, params)
    }

    fn handle_view_page(&self, caller: &Value, provider: &str, request: &Value) -> Result<Value> {
        self.live()?.view_page(caller, provider, request)
    }

    fn call_extension(&self, implementation: &str, method: &str, args: &Value) -> Result<Value> {
        self.live()?.call_extension(implementation, method, args)
    }

    fn call_extension_within(
        &self,
        implementation: &str,
        method: &str,
        args: &Value,
        timeout: Duration,
    ) -> Result<Value> {
        self.live()?
            .call_extension_within(implementation, method, args, timeout)
    }

    fn call_service(
        &self,
        implementation: &str,
        method: &str,
        args: &Value,
        caller: &Value,
        timeout: Duration,
    ) -> Result<Value> {
        self.live()?
            .call_service(implementation, method, args, caller, timeout)
    }
}

#[cfg(test)]
#[path = "loader_test.rs"]
mod tests;
