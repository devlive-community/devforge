use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use devforge_base::{Error, PluginId, Result};
use devforge_ext::{ExtensionPointDescriptor, ExtensionRegistry, MessageBus, Scope};
use devforge_plugin_manifest::Manifest;
use devforge_plugin_resolver::Environment;
use semver::Version;
use serde_json::{Value, json};

use super::{ChangeOutcome, PluginInstance, PluginLoader, PluginManager};
use crate::{InstallReason, Origin, PluginRecord, PluginRegistry, PluginState, Trigger};

const IMPORTERS: &str = "org.devlive.devforge.platform.projectImporter";

pub(super) fn id(name: &str) -> PluginId {
    PluginId::parse(&format!("org.devlive.devforge.{name}")).expect("id")
}

pub(super) fn manifest(name: &str, version: &str, extra_plugin: &str, body: &str) -> Manifest {
    Manifest::parse(&format!(
        "schema = 1\n[plugin]\nid = \"org.devlive.devforge.{name}\"\nname = \"plugin.{name}.name\"\nversion = \"{version}\"\nruntime = \"wasm\"\nentry = \"plugin.wasm\"\n{extra_plugin}\n[compatibility]\nplatform = \"^1.0\"\n{body}"
    ))
    .unwrap_or_else(|e| panic!("{name}: {e}"))
}

pub(super) fn depends_on(name: &str) -> String {
    format!("[dependencies]\n\"org.devlive.devforge.{name}\" = \"*\"")
}

/// What the scripted runtime does, by plugin name and version.
#[derive(Default)]
pub(super) struct Script {
    pub(super) fail_activation: BTreeSet<String>,
    pub(super) leak: BTreeSet<String>,
    fail_import: BTreeSet<String>,
    pub(super) fail_migration: BTreeSet<String>,
}

#[derive(Default)]
pub(super) struct Runtime {
    log: Mutex<Vec<String>>,
    pub(super) script: Mutex<Script>,
    /// Instances kept alive on purpose to simulate a leak.
    leaked: Mutex<Vec<Arc<Counter>>>,
}

impl Runtime {
    fn note(&self, line: String) {
        self.log.lock().expect("lock").push(line);
    }

    pub(super) fn take_log(&self) -> Vec<String> {
        std::mem::take(&mut *self.log.lock().expect("lock"))
    }
}

/// A plugin that counts; its count is its state.
struct Counter {
    key: String,
    count: Mutex<i64>,
    runtime: Arc<Runtime>,
}

impl PluginInstance for Counter {
    fn activate(&self) -> Result<()> {
        if self
            .runtime
            .script
            .lock()
            .expect("lock")
            .fail_activation
            .contains(&self.key)
        {
            return Err(Error::new("test.activation.refused"));
        }
        self.runtime.note(format!("activate {}", self.key));
        Ok(())
    }

    fn deactivate(&self) -> Result<()> {
        self.runtime.note(format!("deactivate {}", self.key));
        Ok(())
    }

    fn export_state(&self) -> Result<Option<Value>> {
        Ok(Some(json!(*self.count.lock().expect("lock"))))
    }

    fn import_state(&self, state: &Value) -> Result<()> {
        if self
            .runtime
            .script
            .lock()
            .expect("lock")
            .fail_import
            .contains(&self.key)
        {
            return Err(Error::new("test.import.refused"));
        }
        *self.count.lock().expect("lock") = state.as_i64().unwrap_or_default();
        Ok(())
    }

    /// Wraps the values to show which migration ran.
    fn migrate_settings(&self, from: u32, to: u32, values: &Value) -> Result<Option<Value>> {
        if self
            .runtime
            .script
            .lock()
            .expect("lock")
            .fail_migration
            .contains(&self.key)
        {
            return Err(Error::new("test.migration.refused"));
        }
        self.runtime
            .note(format!("migrate {} {from}->{to}", self.key));
        Ok(Some(json!({ "migrated": [from, to], "from": values })))
    }
}

struct Loader(Arc<Runtime>);

impl PluginLoader for Loader {
    fn load(&self, record: &PluginRecord, scope: &Arc<Scope>) -> Result<Arc<dyn PluginInstance>> {
        let name = record
            .id()
            .as_str()
            .trim_start_matches("org.devlive.devforge.");
        let key = format!("{name}@{}", record.manifest.plugin.version);
        let counter = Arc::new(Counter {
            key: key.clone(),
            count: Mutex::new(0),
            runtime: Arc::clone(&self.0),
        });
        scope.track("counter", &counter);
        if self.0.script.lock().expect("lock").leak.contains(&key) {
            self.0
                .leaked
                .lock()
                .expect("lock")
                .push(Arc::clone(&counter));
        }
        Ok(counter)
    }
}

pub(super) struct World {
    pub(super) manager: PluginManager,
    pub(super) runtime: Arc<Runtime>,
    extensions: Arc<ExtensionRegistry>,
}

impl World {
    pub(super) fn new() -> Self {
        let extensions = Arc::new(ExtensionRegistry::new());
        extensions
            .declare(ExtensionPointDescriptor {
                id: IMPORTERS.to_string(),
                owner: PluginId::platform(),
                dynamic: true,
                declarative: true,
            })
            .expect("declare");
        let plugins = Arc::new(PluginRegistry::new(
            MessageBus::new("app"),
            Environment {
                platform: Version::new(1, 2, 0),
                api: BTreeMap::new(),
            },
        ));
        let runtime = Arc::new(Runtime::default());
        let manager = PluginManager::new(
            plugins,
            Arc::clone(&extensions),
            Arc::new(Loader(Arc::clone(&runtime))),
            Scope::root("app"),
        );
        Self {
            manager,
            runtime,
            extensions,
        }
    }

    /// Reconfigures the manager.
    pub(super) fn with_manager(mut self, f: impl FnOnce(PluginManager) -> PluginManager) -> Self {
        let placeholder = PluginManager::new(
            Arc::clone(self.manager.plugins()),
            Arc::clone(&self.extensions),
            Arc::new(Loader(Arc::clone(&self.runtime))),
            Scope::root("placeholder"),
        );
        let manager = std::mem::replace(&mut self.manager, placeholder);
        self.manager = f(manager);
        self
    }

    pub(super) fn install(&self, manifest: Manifest) -> ChangeOutcome {
        self.manager
            .install(
                manifest,
                PathBuf::from("/plugins"),
                Origin::User,
                BTreeSet::from([InstallReason::Explicit]),
            )
            .expect("install")
    }

    pub(super) fn state(&self, name: &str) -> Option<PluginState> {
        self.manager.plugins().state(&id(name))
    }

    fn count(&self, name: &str) -> Option<Value> {
        self.manager
            .instance(&id(name))
            .and_then(|instance| instance.export_state().expect("export"))
    }

    fn set_count(&self, name: &str, value: i64) {
        self.manager
            .instance(&id(name))
            .expect("running")
            .import_state(&json!(value))
            .expect("import");
    }

    fn importers(&self) -> Vec<String> {
        self.extensions
            .extensions(IMPORTERS)
            .iter()
            .filter_map(|ext| ext.id.clone())
            .collect()
    }
}

pub(super) fn applied(outcome: &ChangeOutcome) -> (&BTreeSet<PluginId>, &Vec<Error>) {
    match outcome {
        ChangeOutcome::Applied { cascade, failed } => (cascade, failed),
        other => panic!("not applied: {other:?}"),
    }
}

pub(super) fn names(list: &[&str]) -> BTreeSet<PluginId> {
    list.iter().map(|name| id(name)).collect()
}

const IMPORTER: &str =
    "[[extensions.\"org.devlive.devforge.platform.projectImporter\"]]\nid = \"maven\"";

#[test]
fn a_brief_run_starts_only_what_it_needs() {
    let world = World::new();
    world.manager.set_brief();
    world.install(manifest(
        "boot",
        "1.0.0",
        "",
        "[activation]\non = [\"onStartup\"]",
    ));
    assert_eq!(world.state("boot"), Some(PluginState::Resolved));
    world.manager.activate(&id("boot")).expect("activate");
    assert_eq!(world.state("boot"), Some(PluginState::Active));
}

#[test]
fn installs_and_activates_on_startup_or_trigger() {
    let world = World::new();
    let outcome = world.install(manifest(
        "maven",
        "1.0.0",
        "",
        &format!("[activation]\non = [\"command:maven.*\"]\n{IMPORTER}"),
    ));
    let (cascade, failed) = applied(&outcome);
    assert!(cascade.is_empty() && failed.is_empty());
    // Contributions are live without running any code.
    assert_eq!(world.state("maven"), Some(PluginState::Resolved));
    assert_eq!(world.importers(), ["maven"]);
    assert!(world.runtime.take_log().is_empty());

    assert!(world.manager.workspace_patterns().is_empty());
    let triggered = world
        .manager
        .triggered(&Trigger::Command("maven.reload".into()));
    assert_eq!(triggered, names(&["maven"]));
    world.manager.activate(&id("maven")).expect("activate");
    assert_eq!(world.state("maven"), Some(PluginState::Active));
    assert!(
        world
            .manager
            .triggered(&Trigger::Command("maven.reload".into()))
            .is_empty()
    );

    world.install(manifest(
        "boot",
        "1.0.0",
        "",
        "[activation]\non = [\"onStartup\"]",
    ));
    assert_eq!(world.state("boot"), Some(PluginState::Active));
    assert_eq!(
        world.runtime.take_log(),
        ["activate maven@1.0.0", "activate boot@1.0.0"]
    );
    assert!(
        world
            .manager
            .install(
                manifest("boot", "1.0.0", "", ""),
                PathBuf::from("/x"),
                Origin::User,
                BTreeSet::new()
            )
            .is_err()
    );
}

#[test]
fn workspace_patterns_are_those_of_plugins_not_running_yet() {
    let world = World::new();
    world.install(manifest(
        "maven",
        "1.0.0",
        "",
        "[activation]\non = [\"workspaceContains:**/pom.xml\", \"command:maven.*\"]",
    ));
    let patterns = world.manager.workspace_patterns();
    assert_eq!(
        patterns.get(&id("maven")).map(Vec::as_slice),
        Some(&["**/pom.xml".to_string()][..])
    );
    world.manager.activate(&id("maven")).expect("activate");
    assert!(world.manager.workspace_patterns().is_empty());
}

#[test]
fn a_dependency_installed_later_unblocks_its_dependents() {
    let world = World::new();
    world.install(manifest("spring", "1.0.0", "", &depends_on("maven")));
    assert_eq!(world.state("spring"), Some(PluginState::ResolveFailed));
    world.install(manifest("maven", "1.0.0", "", ""));
    assert_eq!(world.state("spring"), Some(PluginState::Resolved));
}

#[test]
fn updates_with_state_and_restarts_dependents() {
    let world = World::new();
    world.install(manifest("maven", "1.0.0", "", IMPORTER));
    world.install(manifest("spring", "1.0.0", "", &depends_on("maven")));
    world.manager.activate(&id("maven")).expect("activate");
    world.manager.activate(&id("spring")).expect("activate");
    world.set_count("maven", 41);
    world.runtime.take_log();

    let outcome = world
        .manager
        .update(
            manifest("maven", "1.1.0", "", IMPORTER),
            PathBuf::from("/new"),
        )
        .expect("update");
    let (cascade, failed) = applied(&outcome);
    assert_eq!(*cascade, names(&["spring"]));
    assert!(failed.is_empty(), "{failed:?}");
    assert_eq!(
        world.runtime.take_log(),
        [
            "deactivate spring@1.0.0",
            "deactivate maven@1.0.0",
            "activate maven@1.1.0",
            "activate spring@1.0.0",
        ]
    );
    assert_eq!(world.count("maven"), Some(json!(41)));
    let record = world.manager.plugins().get(&id("maven")).expect("record");
    assert_eq!(record.manifest.plugin.version, Version::new(1, 1, 0));
    assert_eq!(record.location, PathBuf::from("/new"));
    assert_eq!(world.importers(), ["maven"]);
}

#[test]
fn a_failed_update_rolls_back_to_the_old_version() {
    let world = World::new();
    world.install(manifest("maven", "1.0.0", "", IMPORTER));
    world.install(manifest("spring", "1.0.0", "", &depends_on("maven")));
    world.manager.activate(&id("maven")).expect("activate");
    world.manager.activate(&id("spring")).expect("activate");
    world.set_count("maven", 7);
    world
        .runtime
        .script
        .lock()
        .expect("lock")
        .fail_activation
        .insert("maven@2.0.0".into());
    world.runtime.take_log();

    let error = world
        .manager
        .update(
            manifest("maven", "2.0.0", "", IMPORTER),
            PathBuf::from("/new"),
        )
        .expect_err("refused");
    assert_eq!(error.code(), "plugin.update.failed");
    assert_eq!(
        error.cause().map(Error::code),
        Some("plugin.activation.failed")
    );
    let record = world.manager.plugins().get(&id("maven")).expect("record");
    assert_eq!(record.manifest.plugin.version, Version::new(1, 0, 0));
    assert_eq!(record.state, PluginState::Active);
    assert_eq!(world.state("spring"), Some(PluginState::Active));
    assert_eq!(world.count("maven"), Some(json!(7)));
    assert_eq!(world.importers(), ["maven"]);
    assert_eq!(
        world.runtime.take_log(),
        [
            "deactivate spring@1.0.0",
            "deactivate maven@1.0.0",
            "activate maven@1.0.0",
            "activate spring@1.0.0",
        ]
    );
}

/// Files that note when they move, failing to apply on request.
struct Files {
    runtime: Arc<Runtime>,
    fail: bool,
}

impl super::UpdateFiles for Files {
    fn apply(&mut self) -> Result<()> {
        self.runtime.note("move files".into());
        if self.fail {
            return Err(Error::new("test.files.busy"));
        }
        Ok(())
    }

    fn undo(&mut self) {
        self.runtime.note("put files back".into());
    }
}

#[test]
fn update_files_move_while_neither_version_runs() {
    let world = World::new();
    world.install(manifest("maven", "1.0.0", "", ""));
    world.manager.activate(&id("maven")).expect("activate");
    world.set_count("maven", 5);
    world.runtime.take_log();

    let mut files = Files {
        runtime: Arc::clone(&world.runtime),
        fail: false,
    };
    let outcome = world
        .manager
        .update_with(
            manifest("maven", "1.1.0", "", ""),
            PathBuf::from("/plugins"),
            &mut files,
        )
        .expect("update");
    applied(&outcome);
    assert_eq!(
        world.runtime.take_log(),
        [
            "deactivate maven@1.0.0",
            "move files",
            "activate maven@1.1.0"
        ]
    );
    assert_eq!(world.count("maven"), Some(json!(5)));
}

#[test]
fn files_that_cannot_move_leave_the_old_version_running() {
    let world = World::new();
    world.install(manifest("maven", "1.0.0", "", ""));
    world.manager.activate(&id("maven")).expect("activate");
    world.set_count("maven", 5);
    world.runtime.take_log();

    let mut files = Files {
        runtime: Arc::clone(&world.runtime),
        fail: true,
    };
    let error = world
        .manager
        .update_with(
            manifest("maven", "1.1.0", "", ""),
            PathBuf::from("/plugins"),
            &mut files,
        )
        .expect_err("busy");
    assert_eq!(error.code(), "test.files.busy");
    assert_eq!(
        world.runtime.take_log(),
        [
            "deactivate maven@1.0.0",
            "move files",
            "activate maven@1.0.0"
        ]
    );
    assert_eq!(world.state("maven"), Some(PluginState::Active));
    assert_eq!(world.count("maven"), Some(json!(5)));
}

#[test]
fn a_failed_update_puts_the_files_back_before_the_old_version_starts() {
    let world = World::new();
    world.install(manifest("maven", "1.0.0", "", ""));
    world.manager.activate(&id("maven")).expect("activate");
    world
        .runtime
        .script
        .lock()
        .expect("lock")
        .fail_activation
        .insert("maven@2.0.0".into());
    world.runtime.take_log();

    let mut files = Files {
        runtime: Arc::clone(&world.runtime),
        fail: false,
    };
    world
        .manager
        .update_with(
            manifest("maven", "2.0.0", "", ""),
            PathBuf::from("/plugins"),
            &mut files,
        )
        .expect_err("refused");
    assert_eq!(
        world.runtime.take_log(),
        [
            "deactivate maven@1.0.0",
            "move files",
            "put files back",
            "activate maven@1.0.0",
        ]
    );
    assert_eq!(world.state("maven"), Some(PluginState::Active));
}

#[test]
fn an_unresolvable_update_rolls_back() {
    let world = World::new();
    world.install(manifest("maven", "1.0.0", "", ""));
    let needs_missing = manifest("maven", "1.1.0", "", &depends_on("gradle"));
    let error = world
        .manager
        .update(needs_missing, PathBuf::from("/new"))
        .expect_err("unresolved");
    assert_eq!(
        error.cause().map(Error::code),
        Some("plugin.update.unresolved")
    );
    assert_eq!(world.state("maven"), Some(PluginState::Resolved));
    let record = world.manager.plugins().get(&id("maven")).expect("record");
    assert_eq!(record.manifest.plugin.version, Version::new(1, 0, 0));
}

#[test]
fn a_failed_rollback_leaves_the_plugin_pending_restart() {
    let world = World::new();
    world.install(manifest("maven", "1.0.0", "", ""));
    world.manager.activate(&id("maven")).expect("activate");
    {
        let mut script = world.runtime.script.lock().expect("lock");
        script.fail_import.insert("maven@2.0.0".into());
        script.fail_activation.insert("maven@1.0.0".into());
    }
    let error = world
        .manager
        .update(manifest("maven", "2.0.0", "", ""), PathBuf::from("/new"))
        .expect_err("refused");
    assert_eq!(error.code(), "plugin.update.failed");
    assert_eq!(world.state("maven"), Some(PluginState::PendingRestart));
    let problem = world
        .manager
        .plugins()
        .get(&id("maven"))
        .and_then(|r| r.problem)
        .expect("problem");
    assert_eq!(problem.code(), "plugin.update.failed");
    assert!(world.manager.instance(&id("maven")).is_none());
}

#[test]
fn uninstall_stops_dependents_and_keeps_contributions_waiting() {
    let world = World::new();
    world.install(manifest(
        "maven",
        "1.0.0",
        "",
        "[[extension-points]]\nname = \"importContributor\"\ndynamic = true\ndeclarative = true",
    ));
    world.install(manifest("spring", "1.0.0", "", &depends_on("maven")));
    world.install(manifest(
        "lombok",
        "1.0.0",
        "",
        "[[extensions.\"org.devlive.devforge.maven.importContributor\"]]\nid = \"lombok\"",
    ));
    world.manager.activate(&id("maven")).expect("activate");
    world.manager.activate(&id("spring")).expect("activate");
    world.manager.activate(&id("lombok")).expect("activate");
    world.runtime.take_log();

    let outcome = world.manager.uninstall(&id("maven")).expect("uninstall");
    let (cascade, failed) = applied(&outcome);
    assert_eq!(*cascade, names(&["spring", "lombok"]));
    assert!(failed.is_empty(), "{failed:?}");
    assert_eq!(world.state("maven"), None);
    // Without maven, spring cannot run; lombok can and comes back.
    assert_eq!(world.state("spring"), Some(PluginState::ResolveFailed));
    assert_eq!(world.state("lombok"), Some(PluginState::Active));
    let log = world.runtime.take_log();
    assert_eq!(
        log.last().map(String::as_str),
        Some("activate lombok@1.0.0")
    );
    assert!(log.contains(&"deactivate spring@1.0.0".to_string()));

    // Reinstalling maven brings the point back with lombok's waiting extension attached.
    world.install(manifest(
        "maven",
        "1.0.0",
        "",
        "[[extension-points]]\nname = \"importContributor\"\ndynamic = true\ndeclarative = true",
    ));
    let lombok = world
        .extensions
        .extensions("org.devlive.devforge.maven.importContributor");
    assert_eq!(lombok.len(), 1);
    assert_eq!(world.state("spring"), Some(PluginState::Resolved));
}

#[test]
fn a_leak_ends_in_pending_restart() {
    let world = World::new();
    world.install(manifest("maven", "1.0.0", "", ""));
    world.manager.activate(&id("maven")).expect("activate");
    world
        .runtime
        .script
        .lock()
        .expect("lock")
        .leak
        .insert("maven@1.0.0".into());
    // The leak is planted by the loader, so start a fresh instance under the script.
    world.manager.unload(&id("maven")).expect("unload");
    world.manager.activate(&id("maven")).expect("activate");

    let outcome = world.manager.uninstall(&id("maven")).expect("uninstall");
    let ChangeOutcome::PendingRestart { problems } = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(problems[0].code(), "plugin.unload.leak");
    assert_eq!(world.state("maven"), Some(PluginState::PendingRestart));
}

#[test]
fn unload_stops_code_but_keeps_contributions() {
    let world = World::new();
    world.install(manifest("maven", "1.0.0", "", IMPORTER));
    world.install(manifest("spring", "1.0.0", "", &depends_on("maven")));
    world.manager.activate(&id("maven")).expect("activate");
    world.manager.activate(&id("spring")).expect("activate");
    world.runtime.take_log();

    let outcome = world.manager.unload(&id("maven")).expect("unload");
    applied(&outcome);
    assert_eq!(world.state("maven"), Some(PluginState::Unloaded));
    assert_eq!(world.state("spring"), Some(PluginState::Unloaded));
    assert!(world.manager.running_ids().is_empty());
    assert_eq!(world.importers(), ["maven"]);
    assert_eq!(
        world.runtime.take_log(),
        ["deactivate spring@1.0.0", "deactivate maven@1.0.0"]
    );
    world.manager.activate(&id("maven")).expect("reactivate");
}

#[test]
fn changes_needing_a_restart_change_nothing() {
    let world = World::new();
    world.install(manifest("maven", "1.0.0", "", ""));
    world.manager.activate(&id("maven")).expect("activate");
    let outcome = world
        .manager
        .update(
            manifest("maven", "2.0.0", "dynamic = false", ""),
            PathBuf::from("/new"),
        )
        .expect("update");
    let ChangeOutcome::RestartRequired { reasons } = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(reasons[0].code(), "plugin.dynamic.opted-out");
    assert_eq!(world.state("maven"), Some(PluginState::Active));
    let record = world.manager.plugins().get(&id("maven")).expect("record");
    assert_eq!(record.manifest.plugin.version, Version::new(1, 0, 0));

    let native = Manifest::parse(
        "schema = 1\n[plugin]\nid = \"org.devlive.devforge.java\"\nname = \"plugin.java.name\"\nversion = \"1.0.0\"\nruntime = \"native\"\nentry = \"java\"",
    )
    .expect("manifest");
    assert!(matches!(
        world.install(native),
        ChangeOutcome::RestartRequired { .. }
    ));
    assert_eq!(world.state("java"), None);
}
