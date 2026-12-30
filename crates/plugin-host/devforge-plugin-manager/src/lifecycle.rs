//! Changes to plugins while the IDE runs: install, update, uninstall and unload without a
//! restart whenever [`check_dynamic`] allows it.
//!
//! Plugin code is started through a [`PluginLoader`], one per runtime, so the manager works the
//! same for WASM, process and native plugins. Each running plugin owns a child scope of the
//! application scope; stopping a plugin first removes its instance from lookup (new calls no
//! longer reach it), then deactivates it, disposes the scope and checks for leaks. A leak ends
//! the change in `PendingRestart`, finished at the next start.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use std::time::{Duration, Instant};

#[path = "quarantine.rs"]
mod quarantine;
pub use quarantine::{CrashPolicy, FailureRelay, FailureWindow};

#[path = "toggle.rs"]
mod toggle;
pub use toggle::DisableImpact;

#[path = "rollback.rs"]
mod rollback;
pub use rollback::{KeptVersion, kept_version};

#[path = "packs.rs"]
mod packs;

#[path = "settings_migration.rs"]
mod settings_migration;

#[path = "entitlement_change.rs"]
mod entitlement_change;
pub use packs::{PackChanges, pack_changes};
pub use settings_migration::{PluginSettingsStore, StoredSettings};

use devforge_base::{Error, PluginId, Result};
use devforge_ext::{ExtensionRegistry, Scope};
use devforge_plugin_manifest::Manifest;
use serde_json::Value;

use crate::activation::{ActivationIndex, Trigger};
use crate::contributions::{load_contributions, unload_contributions};
use crate::dynamic::{DynamicCheck, check_dynamic, check_dynamic_manifest};
use crate::layout::PluginDirs;
use crate::registry::{InstallReason, Origin, PluginRecord, PluginRegistry};
use crate::state::{PluginEvent, PluginState};

/// How long a call into a plugin may take to end once the plugin is stopped.
const CALLS_END: Duration = Duration::from_secs(2);

/// Running plugin code, whatever the runtime.
pub trait PluginInstance: Send + Sync {
    fn activate(&self) -> Result<()>;

    fn deactivate(&self) -> Result<()> {
        Ok(())
    }

    /// State handed to the next version on update; `None` keeps nothing.
    fn export_state(&self) -> Result<Option<Value>> {
        Ok(None)
    }

    fn import_state(&self, _state: &Value) -> Result<()> {
        Ok(())
    }

    /// Runs a command the plugin contributes.
    fn handle_command(&self, id: &str, _args: &Value) -> Result<Value> {
        Err(Error::new("plugin.command.unsupported").with("command", id))
    }

    /// Delivers a bus event the plugin subscribed to.
    fn handle_event(&self, _topic: &str, _event: &Value) -> Result<()> {
        Ok(())
    }

    /// A call from one of the plugin's own UI modules: `caller` says where from
    /// (`{window, project?}`).
    fn handle_ui_request(&self, _caller: &Value, method: &str, _params: &Value) -> Result<Value> {
        Err(Error::new("plugin.ui-request.unsupported").with("method", method))
    }

    /// One page of the plugin's own view data `provider` (`request` is
    /// `{parent?, query, offset, limit}`), for its declarative view in `caller`'s window.
    fn handle_view_page(&self, _caller: &Value, provider: &str, _request: &Value) -> Result<Value> {
        Err(Error::new("plugin.view-provider.unsupported").with("provider", provider))
    }

    /// Calls a method of an extension implementation the plugin contributes.
    fn call_extension(&self, implementation: &str, method: &str, _args: &Value) -> Result<Value> {
        Err(Error::new("plugin.extension.unsupported")
            .with("implementation", implementation)
            .with("method", method))
    }

    /// [`Self::call_extension`] for a call that may take up to `timeout`, such as one that
    /// prepares what a debugger needs. Code that cannot be waited for longer answers as
    /// `call_extension` does.
    fn call_extension_within(
        &self,
        implementation: &str,
        method: &str,
        args: &Value,
        _timeout: Duration,
    ) -> Result<Value> {
        self.call_extension(implementation, method, args)
    }

    /// Calls a method of a service the plugin declares (`[[services]]` with `impl =
    /// "<implementation>"`) for `caller` (`{plugin, dir}`), the plugin that depends on it.
    /// The call may take up to `timeout`: a service can do long work.
    fn call_service(
        &self,
        implementation: &str,
        method: &str,
        _args: &Value,
        _caller: &Value,
        _timeout: Duration,
    ) -> Result<Value> {
        Err(Error::new("plugin.service.unsupported")
            .with("implementation", implementation)
            .with("method", method))
    }

    /// Converts settings stored for layout version `from` to layout `to`, before activation.
    /// `None` keeps the values as they are.
    fn migrate_settings(&self, _from: u32, _to: u32, _values: &Value) -> Result<Option<Value>> {
        Ok(None)
    }
}

/// Instantiates plugin code. Everything the instance registers must belong to `scope`.
pub trait PluginLoader: Send + Sync {
    fn load(&self, record: &PluginRecord, scope: &Arc<Scope>) -> Result<Arc<dyn PluginInstance>>;
}

/// What a change did.
#[derive(Debug, Clone, PartialEq)]
pub enum ChangeOutcome {
    /// Applied at once. `cascade` were stopped and restarted (or left stopped when they can no
    /// longer run); `failed` lists what went wrong with them, without undoing the change.
    Applied {
        cascade: BTreeSet<PluginId>,
        failed: Vec<Error>,
    },
    /// Nothing changed: the change needs a restart, for these reasons.
    RestartRequired { reasons: Vec<Error> },
    /// The plugin was stopped but did not unload cleanly; it is `PendingRestart` and the
    /// change completes at the next start.
    PendingRestart { problems: Vec<Error> },
}

struct Running {
    instance: Arc<dyn PluginInstance>,
    scope: Arc<Scope>,
}

#[derive(Default)]
struct Loaded {
    /// Plugins whose declarative contributions are registered.
    contributions: BTreeSet<PluginId>,
    activation: ActivationIndex,
}

pub struct PluginManager {
    plugins: Arc<PluginRegistry>,
    extensions: Arc<ExtensionRegistry>,
    loader: Arc<dyn PluginLoader>,
    root: Arc<Scope>,
    /// Serializes lifecycle operations.
    operation: Mutex<Loaded>,
    running: RwLock<BTreeMap<PluginId, Running>>,
    crash_policy: CrashPolicy,
    /// Recent failures per plugin, for quarantine.
    failures: Mutex<BTreeMap<PluginId, FailureWindow>>,
    /// Where disabled and quarantined plugins are remembered across starts.
    disabled: Option<Mutex<crate::disabled::DisabledList>>,
    /// Where plugin settings are kept, and where snapshots of them go before an update.
    settings: Option<(Arc<dyn PluginSettingsStore>, PluginDirs)>,
    /// Settings that could not be migrated since the last look.
    settings_problems: Mutex<Vec<Error>>,
    /// Whether nothing is started for the startup itself.
    brief: AtomicBool,
}

impl std::fmt::Debug for PluginManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PluginManager")
            .field("running", &self.running_ids())
            .finish_non_exhaustive()
    }
}

/// Puts an update's files in place while neither version runs.
pub trait UpdateFiles {
    /// Moves the new version's files in place. On error the old files are where they were.
    fn apply(&mut self) -> Result<()>;

    /// Puts the old version's files back after a successful [`apply`](Self::apply).
    fn undo(&mut self);
}

/// The new version's files are in place already.
struct FilesInPlace;

impl UpdateFiles for FilesInPlace {
    fn apply(&mut self) -> Result<()> {
        Ok(())
    }

    fn undo(&mut self) {}
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

fn not_found(id: &PluginId) -> Error {
    Error::new("plugin.not-found").with("plugin", id.as_str())
}

impl PluginManager {
    /// `root` is the application scope; each running plugin gets a child `plugin:<id>`.
    pub fn new(
        plugins: Arc<PluginRegistry>,
        extensions: Arc<ExtensionRegistry>,
        loader: Arc<dyn PluginLoader>,
        root: Arc<Scope>,
    ) -> Self {
        Self {
            plugins,
            extensions,
            loader,
            root,
            operation: Mutex::new(Loaded::default()),
            running: RwLock::new(BTreeMap::new()),
            crash_policy: CrashPolicy::default(),
            failures: Mutex::new(BTreeMap::new()),
            disabled: None,
            settings: None,
            settings_problems: Mutex::new(Vec::new()),
            brief: AtomicBool::new(false),
        }
    }

    pub fn plugins(&self) -> &Arc<PluginRegistry> {
        &self.plugins
    }

    /// The running instance of `id`. Gone as soon as the plugin starts to stop.
    pub fn instance(&self, id: &PluginId) -> Option<Arc<dyn PluginInstance>> {
        self.running
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .get(id)
            .map(|running| Arc::clone(&running.instance))
    }

    pub fn running_ids(&self) -> BTreeSet<PluginId> {
        self.running
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .keys()
            .cloned()
            .collect()
    }

    /// Resolves every plugin and makes the registered contributions and activation events
    /// match the states. Call after registering plugins at startup.
    pub fn sync(&self) {
        let mut loaded = lock(&self.operation);
        self.sync_locked(&mut loaded);
    }

    /// Activates a resolved plugin. Activating a running plugin does nothing.
    pub fn activate(&self, id: &PluginId) -> Result<()> {
        let _loaded = lock(&self.operation);
        self.activate_locked(id)
    }

    /// The `workspaceContains` globs of plugins that could still activate (resolved, not
    /// running), to look for in a project that opens.
    pub fn workspace_patterns(&self) -> BTreeMap<PluginId, Vec<String>> {
        let loaded = lock(&self.operation);
        let running = self.running_ids();
        loaded
            .activation
            .workspace_patterns()
            .into_iter()
            .filter(|(id, _)| !running.contains(id))
            .filter(|(id, _)| {
                matches!(
                    self.plugins.state(id),
                    Some(PluginState::Resolved | PluginState::Unloaded)
                )
            })
            .collect()
    }

    /// Plugins that `trigger` should activate now: resolved, not running, with a matching
    /// event.
    pub fn triggered(&self, trigger: &Trigger) -> BTreeSet<PluginId> {
        let loaded = lock(&self.operation);
        let running = self.running_ids();
        loaded
            .activation
            .matching(trigger)
            .into_iter()
            .filter(|id| !running.contains(id))
            .filter(|id| {
                matches!(
                    self.plugins.state(id),
                    Some(PluginState::Resolved | PluginState::Unloaded)
                )
            })
            .collect()
    }

    /// Installs a plugin unpacked at `location`. Its contributions go live at once; its code
    /// starts now only when it activates on startup.
    pub fn install(
        &self,
        manifest: Manifest,
        location: PathBuf,
        origin: Origin,
        reasons: BTreeSet<InstallReason>,
    ) -> Result<ChangeOutcome> {
        let mut loaded = lock(&self.operation);
        let id = manifest.id().clone();
        if self.plugins.get(&id).is_some() {
            return Err(Error::new("plugin.already-registered").with("plugin", id.as_str()));
        }
        let cascade = match check_dynamic_manifest(&self.plugins, &self.extensions, &manifest) {
            DynamicCheck::Dynamic { cascade } => cascade,
            DynamicCheck::RestartRequired { reasons, .. } => {
                return Ok(ChangeOutcome::RestartRequired { reasons });
            }
        };
        self.plugins
            .register(manifest, location, origin, reasons, false)?;
        self.sync_locked(&mut loaded);
        let failed = self.start_on_startup(&loaded);
        Ok(ChangeOutcome::Applied { cascade, failed })
    }

    /// Stops the code of `id` and of every plugin that must stop with it. Contributions stay;
    /// the plugins activate again on their next trigger.
    pub fn unload(&self, id: &PluginId) -> Result<ChangeOutcome> {
        let mut loaded = lock(&self.operation);
        let cascade = match check_dynamic(&self.plugins, &self.extensions, id)? {
            DynamicCheck::Dynamic { cascade } => cascade,
            DynamicCheck::RestartRequired { reasons, .. } => {
                return Ok(ChangeOutcome::RestartRequired { reasons });
            }
        };
        let order = self.stop_order(id, &cascade);
        let (own, failed) = self.stop_all(&order, id);
        self.sync_locked(&mut loaded);
        Ok(match own {
            Some(problem) => ChangeOutcome::PendingRestart {
                problems: vec![problem],
            },
            None => ChangeOutcome::Applied { cascade, failed },
        })
    }

    /// Removes a plugin. Plugins that need it stop and stay stopped; contributors to its points
    /// keep their contributions waiting for the points to return.
    pub fn uninstall(&self, id: &PluginId) -> Result<ChangeOutcome> {
        let mut loaded = lock(&self.operation);
        let cascade = match check_dynamic(&self.plugins, &self.extensions, id)? {
            DynamicCheck::Dynamic { cascade } => cascade,
            DynamicCheck::RestartRequired { reasons, .. } => {
                return Ok(ChangeOutcome::RestartRequired { reasons });
            }
        };
        let order = self.stop_order(id, &cascade);
        let was_running = self.running_of(&order);
        let (own, mut failed) = self.stop_all(&order, id);
        if let Some(problem) = own {
            self.sync_locked(&mut loaded);
            return Ok(ChangeOutcome::PendingRestart {
                problems: vec![problem],
            });
        }
        self.forget_contributions(&mut loaded, id);
        self.plugins.unregister(id)?;
        self.sync_locked(&mut loaded);
        failed.extend(self.restart(&order, &was_running, id));
        Ok(ChangeOutcome::Applied { cascade, failed })
    }

    /// Replaces an installed plugin with `manifest` unpacked at `location`, keeping origin,
    /// install reasons and pin. State moves from the old instance to the new one. If the new
    /// version cannot be started, the old one is restored and the error returned; if even
    /// that fails, the plugin is left `PendingRestart`.
    pub fn update(&self, manifest: Manifest, location: PathBuf) -> Result<ChangeOutcome> {
        self.update_with(manifest, location, &mut FilesInPlace)
    }

    /// [`update`](Self::update), with the new version's files put in place by `files` once the
    /// old version has stopped (some systems move no folder whose program runs) and before the
    /// new one starts. When `files` cannot apply, the old version runs again and its error is
    /// returned; when the new version cannot start, `files` is undone before the old one
    /// starts again.
    pub fn update_with(
        &self,
        manifest: Manifest,
        location: PathBuf,
        files: &mut dyn UpdateFiles,
    ) -> Result<ChangeOutcome> {
        let mut loaded = lock(&self.operation);
        let id = manifest.id().clone();
        let old = self.plugins.get(&id).ok_or_else(|| not_found(&id))?;
        let before = check_dynamic(&self.plugins, &self.extensions, &id)?;
        let after = check_dynamic_manifest(&self.plugins, &self.extensions, &manifest);
        let mut reasons = Vec::new();
        let mut cascade = BTreeSet::new();
        for check in [before, after] {
            match check {
                DynamicCheck::Dynamic { cascade: more } => cascade.extend(more),
                DynamicCheck::RestartRequired { reasons: more, .. } => reasons.extend(more),
            }
        }
        if !reasons.is_empty() {
            return Ok(ChangeOutcome::RestartRequired { reasons });
        }

        self.snapshot_settings(&old);
        let order = self.stop_order(&id, &cascade);
        let was_running = self.running_of(&order);
        let state = match self.instance(&id) {
            Some(instance) => instance.export_state().map_err(|cause| {
                Error::new("plugin.update.export-failed")
                    .with("plugin", id.as_str())
                    .caused_by(cause)
            })?,
            None => None,
        };
        let (own, mut failed) = self.stop_all(&order, &id);
        if let Some(problem) = own {
            // The new files still go in place: the next start runs the new version.
            files.apply()?;
            self.sync_locked(&mut loaded);
            return Ok(ChangeOutcome::PendingRestart {
                problems: vec![problem],
            });
        }
        if let Err(error) = files.apply() {
            self.roll_back(
                &mut loaded,
                &old,
                &was_running,
                state.as_ref(),
                &error,
                || {},
            );
            failed.extend(self.restart(&order, &was_running, &id));
            return Err(error);
        }

        let swapped = self.swap(
            &mut loaded,
            &old,
            manifest,
            location,
            &was_running,
            state.as_ref(),
        );
        if let Err(cause) = swapped {
            let error = Error::new("plugin.update.failed")
                .with("plugin", id.as_str())
                .caused_by(cause);
            self.roll_back(
                &mut loaded,
                &old,
                &was_running,
                state.as_ref(),
                &error,
                || files.undo(),
            );
            failed.extend(self.restart(&order, &was_running, &id));
            return Err(error);
        }
        failed.extend(self.restart(&order, &was_running, &id));
        Ok(ChangeOutcome::Applied { cascade, failed })
    }

    /// Replaces the stopped plugin's record and starts the new version as the old one ran.
    fn swap(
        &self,
        loaded: &mut Loaded,
        old: &PluginRecord,
        manifest: Manifest,
        location: PathBuf,
        was_running: &BTreeSet<PluginId>,
        state: Option<&Value>,
    ) -> Result<()> {
        let id = old.id().clone();
        self.replace_record(loaded, old, manifest, location)?;
        match self.plugins.state(&id) {
            Some(PluginState::Resolved) => {}
            _ => {
                let problem = self.plugins.get(&id).and_then(|record| record.problem);
                let error = Error::new("plugin.update.unresolved").with("plugin", id.as_str());
                return Err(match problem {
                    Some(problem) => error.caused_by(problem),
                    None => error,
                });
            }
        }
        if was_running.contains(&id) {
            self.activate_locked(&id)?;
            if let (Some(state), Some(instance)) = (state, self.instance(&id)) {
                instance.import_state(state)?;
            }
        }
        Ok(())
    }

    /// Puts `old` back after a failed update, its files by `undo_files` once the new version
    /// has stopped; on failure the plugin waits for a restart.
    fn roll_back(
        &self,
        loaded: &mut Loaded,
        old: &PluginRecord,
        was_running: &BTreeSet<PluginId>,
        state: Option<&Value>,
        error: &Error,
        undo_files: impl FnOnce(),
    ) {
        let id = old.id().clone();
        let restored = (|| -> Result<()> {
            let stopped = self.stop_one(&id);
            undo_files();
            if let Some(problem) = stopped {
                return Err(problem);
            }
            self.replace_record(loaded, old, (*old.manifest).clone(), old.location.clone())?;
            if was_running.contains(&id) {
                self.activate_locked(&id)?;
                if let (Some(state), Some(instance)) = (state, self.instance(&id)) {
                    instance.import_state(state)?;
                }
            }
            Ok(())
        })();
        if let Err(cause) = restored {
            tracing::error!(plugin = %id, error = %cause, "rolling back a failed update failed");
            let problem = error.clone().caused_by(cause);
            let _ = self
                .plugins
                .transition(&id, PluginEvent::RequireRestart, Some(problem));
            self.sync_locked(loaded);
        }
    }

    /// Unregisters the current record of `old`'s plugin and registers `manifest` in its place.
    fn replace_record(
        &self,
        loaded: &mut Loaded,
        old: &PluginRecord,
        manifest: Manifest,
        location: PathBuf,
    ) -> Result<()> {
        let id = old.id().clone();
        self.forget_contributions(loaded, &id);
        if self.plugins.get(&id).is_some() {
            self.plugins.unregister(&id)?;
        }
        let registered =
            self.plugins
                .register(manifest, location, old.origin, old.reasons.clone(), false);
        if registered.is_err() && self.plugins.get(&id).is_none() {
            // Keep the plugin known even when the new manifest is refused.
            let _ = self.plugins.register(
                (*old.manifest).clone(),
                old.location.clone(),
                old.origin,
                old.reasons.clone(),
                false,
            );
        }
        if old.pinned {
            let _ = self.plugins.set_pinned(&id, true);
        }
        self.sync_locked(loaded);
        registered
    }

    fn activate_locked(&self, id: &PluginId) -> Result<()> {
        if self.instance(id).is_some() {
            return Ok(());
        }
        let record = self.plugins.get(id).ok_or_else(|| not_found(id))?;
        if !matches!(record.state, PluginState::Resolved | PluginState::Unloaded) {
            return Err(Error::new("plugin.not-activatable")
                .with("plugin", id.as_str())
                .with("state", format!("{:?}", record.state)));
        }
        let scope = self.root.child(&format!("plugin:{id}"));
        let started = self.loader.load(&record, &scope).and_then(|instance| {
            self.prepare_settings(&record, &*instance);
            instance.activate().map(|()| instance)
        });
        match started {
            Ok(instance) => {
                self.running
                    .write()
                    .unwrap_or_else(|p| p.into_inner())
                    .insert(id.clone(), Running { instance, scope });
                self.plugins.transition(id, PluginEvent::Activate, None)?;
                Ok(())
            }
            Err(cause) => {
                scope.dispose();
                Err(Error::new("plugin.activation.failed")
                    .with("plugin", id.as_str())
                    .caused_by(cause))
            }
        }
    }

    /// Stops one plugin's code. Returns the leak problem when it did not unload cleanly.
    fn stop_one(&self, id: &PluginId) -> Option<Error> {
        let running = self
            .running
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .remove(id)?;
        let Running { instance, scope } = running;
        let weak = Arc::downgrade(&instance);
        if let Err(error) = instance.deactivate() {
            tracing::warn!(plugin = %id, %error, "plugin deactivation failed");
        }
        drop(instance);
        // A call into the plugin may be returning just now, such as the one whose failure has it
        // stopped; that is no leak.
        let deadline = Instant::now() + CALLS_END;
        let mut leaks = scope.dispose_within(CALLS_END).leaks;
        while weak.strong_count() > 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        if weak.strong_count() > 0 {
            leaks.push(format!("{}: instance", scope.path()));
        }
        if leaks.is_empty() {
            let _ = self.plugins.transition(id, PluginEvent::Unload, None);
            return None;
        }
        let problem = Error::new("plugin.unload.leak")
            .with("plugin", id.as_str())
            .with("objects", leaks);
        let _ = self
            .plugins
            .transition(id, PluginEvent::RequireRestart, Some(problem.clone()));
        Some(problem)
    }

    /// Stops `order`; returns the problem of `target` separately from the others'.
    fn stop_all(&self, order: &[PluginId], target: &PluginId) -> (Option<Error>, Vec<Error>) {
        let mut own = None;
        let mut others = Vec::new();
        for plugin in order {
            if let Some(problem) = self.stop_one(plugin) {
                if plugin == target {
                    own = Some(problem);
                } else {
                    others.push(problem);
                }
            }
        }
        (own, others)
    }

    /// Restarts the plugins of `order` that ran before and can run again, dependencies first.
    fn restart(
        &self,
        order: &[PluginId],
        was_running: &BTreeSet<PluginId>,
        target: &PluginId,
    ) -> Vec<Error> {
        order
            .iter()
            .rev()
            .filter(|plugin| *plugin != target && was_running.contains(*plugin))
            .filter(|plugin| {
                matches!(
                    self.plugins.state(plugin),
                    Some(PluginState::Resolved | PluginState::Unloaded)
                )
            })
            .filter_map(|plugin| self.activate_locked(plugin).err())
            .collect()
    }

    fn running_of(&self, plugins: &[PluginId]) -> BTreeSet<PluginId> {
        let running = self.running_ids();
        plugins
            .iter()
            .filter(|plugin| running.contains(*plugin))
            .cloned()
            .collect()
    }

    /// `target` and `cascade`, each plugin after every plugin of the set that requires it.
    fn stop_order(&self, target: &PluginId, cascade: &BTreeSet<PluginId>) -> Vec<PluginId> {
        let mut remaining: BTreeSet<PluginId> = cascade.clone();
        remaining.insert(target.clone());
        let requires = |plugin: &PluginId, other: &PluginId| {
            self.plugins
                .get(plugin)
                .is_some_and(|record| record.manifest.dependencies.contains_key(other))
        };
        let mut order = Vec::new();
        while !remaining.is_empty() {
            let next = remaining
                .iter()
                .find(|candidate| {
                    !remaining
                        .iter()
                        .any(|other| other != *candidate && requires(other, candidate))
                })
                .or_else(|| remaining.iter().next())
                .cloned()
                .expect("not empty");
            remaining.remove(&next);
            order.push(next);
        }
        order
    }

    fn forget_contributions(&self, loaded: &mut Loaded, id: &PluginId) {
        if loaded.contributions.remove(id) {
            unload_contributions(&self.extensions, id);
        }
        loaded.activation.remove(id);
    }

    /// Resolves, then loads or unloads contributions to match each plugin's state.
    fn sync_locked(&self, loaded: &mut Loaded) {
        self.plugins.resolve_all();
        for record in self.plugins.list() {
            let id = record.id().clone();
            let live = record.state.contributes();
            let registered = loaded.contributions.contains(&id);
            if live && !registered {
                let available = |other: &PluginId| {
                    self.plugins
                        .state(other)
                        .is_some_and(PluginState::contributes)
                };
                match load_contributions(&self.extensions, &record.manifest, &available) {
                    Ok(_) => {
                        loaded.contributions.insert(id.clone());
                        loaded.activation.add(&record.manifest);
                    }
                    Err(problem) => {
                        let _ =
                            self.plugins
                                .transition(&id, PluginEvent::ResolveFailed, Some(problem));
                    }
                }
            } else if !live && registered {
                self.forget_contributions(loaded, &id);
            }
        }
    }

    /// For a run that does one thing and ends: plugins start when they are needed, not because
    /// the application does. Set before any is loaded.
    pub fn set_brief(&self) {
        self.brief.store(true, Ordering::Relaxed);
    }

    /// Activates resolved plugins with a startup event that are not running yet.
    fn start_on_startup(&self, loaded: &Loaded) -> Vec<Error> {
        if self.brief.load(Ordering::Relaxed) {
            return Vec::new();
        }
        let running = self.running_ids();
        loaded
            .activation
            .matching(&Trigger::Startup)
            .into_iter()
            .filter(|id| !running.contains(id))
            .filter(|id| self.plugins.state(id) == Some(PluginState::Resolved))
            .filter_map(|id| self.activate_locked(&id).err())
            .collect()
    }
}

#[cfg(test)]
#[path = "lifecycle_test.rs"]
mod tests;
