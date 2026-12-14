use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use devforge_base::{PluginId, Result};
use devforge_bootstrap::apply_pending;
use devforge_ext::{ExtensionRegistry, MessageBus, Scope};
use devforge_plugin_manager::{
    ChangeOutcome, CrashPolicy, FailureRelay, InstallReason, Journal, Origin, PackageBuilder,
    PendingAction, PendingOp, PluginDirs, PluginInstance, PluginLoader, PluginManager,
    PluginRecord, PluginRegistry, PluginState, RuntimeLoaders, StagedPlugin, Staging, Target,
    Trigger, UpdateFiles,
};
use devforge_plugin_manifest::{Manifest, Runtime};
use devforge_plugin_resolver::Environment;
use devforge_process_host::{NoHost, ProcessLoader, RestartPolicy};
use devforge_wasm_host::{Unsupported, WasmEngine, WasmLoader};
use semver::Version;
use serde_json::{Value, json};

use crate::samples::{Sample, counter_process, counter_wasm};

const WASM: &str = "org.devlive.devforge.sample.counter-wasm";
const PROCESS: &str = "org.devlive.devforge.sample.counter-process";
const NATIVE: &str = "org.devlive.devforge.sample.counter-native";

fn id(text: &str) -> PluginId {
    PluginId::parse(text).expect("id")
}

fn version(text: &str) -> Version {
    Version::parse(text).expect("version")
}

fn environment() -> Environment {
    Environment {
        platform: Version::new(1, 0, 0),
        api: BTreeMap::new(),
    }
}

/// A native plugin stands in for a bundled language engine: it cannot be swapped at runtime.
struct NativeLoader;

struct NativeCounter;

impl PluginInstance for NativeCounter {
    fn activate(&self) -> Result<()> {
        Ok(())
    }
}

impl PluginLoader for NativeLoader {
    fn load(&self, _record: &PluginRecord, scope: &Arc<Scope>) -> Result<Arc<dyn PluginInstance>> {
        let instance = Arc::new(NativeCounter);
        scope.track("native", &instance);
        Ok(instance)
    }
}

/// Keeps the live folder aside and moves the staged one in its place.
struct Swap {
    staged: PathBuf,
    live: PathBuf,
    kept: PathBuf,
}

impl UpdateFiles for Swap {
    fn apply(&mut self) -> Result<()> {
        fs::create_dir_all(self.kept.parent().expect("rollback dir")).expect("rollback dir");
        fs::rename(&self.live, &self.kept).expect("keep");
        fs::rename(&self.staged, &self.live).expect("move into place");
        Ok(())
    }

    fn undo(&mut self) {
        panic!("the update failed");
    }
}

struct World {
    temp: tempfile::TempDir,
    dirs: PluginDirs,
    journal: Journal,
    staging: Staging,
    manager: Arc<PluginManager>,
}

impl World {
    fn new(crash_policy: CrashPolicy) -> Self {
        let temp = tempfile::tempdir().expect("tempdir");
        let dirs = PluginDirs::under(temp.path());
        let relay = FailureRelay::new();
        let wasm = WasmLoader::new(WasmEngine::new().expect("engine"), Arc::new(Unsupported))
            .with_failures(Arc::clone(&relay));
        let process = ProcessLoader::new(Arc::new(NoHost))
            .with_policy(RestartPolicy {
                initial_delay: Duration::from_millis(20),
                max_delay: Duration::from_millis(80),
                window: Duration::from_secs(60),
                max_crashes: 2,
            })
            .with_data_root(temp.path().join("plugin-data"))
            .with_failures(Arc::clone(&relay));
        let loaders = RuntimeLoaders::new()
            .with(Runtime::Wasm, Arc::new(wasm))
            .with(Runtime::Process, Arc::new(process))
            .with(Runtime::Native, Arc::new(NativeLoader));
        let manager = Arc::new(
            PluginManager::new(
                Arc::new(PluginRegistry::new(MessageBus::new("app"), environment())),
                Arc::new(ExtensionRegistry::new()),
                Arc::new(loaders),
                Scope::root("app"),
            )
            .with_crash_policy(crash_policy),
        );
        relay.connect(&manager);
        Self {
            journal: Journal::new(dirs.journal()),
            staging: Staging::new(dirs.staging()),
            dirs,
            temp,
            manager,
        }
    }

    /// Packs `sample` at `version` the way `devforge-cli plugin pack` does.
    fn pack(&self, sample: &Sample, version: &str) -> PathBuf {
        let manifest = fs::read_to_string(sample.dir.join("plugin.toml"))
            .expect("manifest")
            .replace("version = \"1.0.0\"", &format!("version = \"{version}\""));
        let mut builder = PackageBuilder::new();
        builder
            .file("plugin.toml", manifest)
            .expect("manifest")
            .file(
                "locales/en.json",
                fs::read(sample.dir.join("locales/en.json")).expect("locale"),
            )
            .expect("locale");
        let binary = fs::read(&sample.binary).expect("binary");
        if sample.executable {
            builder.executable(sample.entry, binary).expect("entry");
        } else {
            builder.file(sample.entry, binary).expect("entry");
        }
        let path = self
            .temp
            .path()
            .join(format!("{}-{version}.dfp", sample.entry.replace('/', "-")));
        builder
            .write(File::create(&path).expect("create"))
            .expect("write");
        path
    }

    fn stage(&self, sample: &Sample, version: &str) -> StagedPlugin {
        self.staging
            .stage(&self.pack(sample, version), &Target::current(environment()))
            .expect("stage")
    }

    /// Installs a staged plugin while the IDE runs.
    fn install(&self, sample: &Sample) -> PluginId {
        let staged = self.stage(sample, "1.0.0");
        let id = staged.manifest.id().clone();
        let live = self.dirs.live(&id);
        fs::rename(&staged.dir, &live).expect("move into place");
        let outcome = self
            .manager
            .install(
                staged.manifest,
                live,
                Origin::User,
                BTreeSet::from([InstallReason::Explicit]),
            )
            .expect("install");
        assert!(
            matches!(outcome, ChangeOutcome::Applied { .. }),
            "{outcome:?}"
        );
        id
    }

    /// Updates to the staged `version` while the IDE runs, keeping the replaced version. The
    /// folders move once the old version has stopped, as the desktop does it.
    fn update(&self, sample: &Sample, version: &str) -> ChangeOutcome {
        let staged = self.stage(sample, version);
        let id = staged.manifest.id().clone();
        let from = self.manager.plugins().get(&id).expect("installed");
        let live = self.dirs.live(&id);
        let mut files = Swap {
            staged: staged.dir,
            live: live.clone(),
            kept: self.dirs.rollback_of(&id, &from.manifest.plugin.version),
        };
        self.manager
            .update_with(staged.manifest, live, &mut files)
            .expect("update")
    }

    fn call(&self, plugin: &str, command: &str) -> Result<Value> {
        self.manager
            .instance(&id(plugin))
            .expect("running")
            .handle_command(command, &Value::Null)
    }

    fn state(&self, plugin: &str) -> Option<PluginState> {
        self.manager.plugins().state(&id(plugin))
    }

    fn version(&self, plugin: &str) -> String {
        self.manager
            .plugins()
            .get(&id(plugin))
            .expect("record")
            .manifest
            .plugin
            .version
            .to_string()
    }

    /// Waits for `plugin` to reach `state`, which happens on another thread.
    fn wait_for(&self, plugin: &str, state: PluginState, mut poke: impl FnMut()) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while self.state(plugin) != Some(state) {
            assert!(
                Instant::now() < deadline,
                "{plugin} never became {state:?}: {:?}",
                self.state(plugin)
            );
            poke();
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

fn applied(outcome: &ChangeOutcome) {
    assert!(
        matches!(outcome, ChangeOutcome::Applied { failed, .. } if failed.is_empty()),
        "{outcome:?}"
    );
}

/// Install, activate on a command, update with state, roll back, unload and uninstall: the
/// whole hot lifecycle of one sample.
fn hot_lifecycle(sample: &Sample, plugin: &str) {
    let world = World::new(CrashPolicy::default());
    world.install(sample);
    assert_eq!(world.state(plugin), Some(PluginState::Resolved));
    let triggered = world
        .manager
        .triggered(&Trigger::Command("counter.increment".into()));
    assert_eq!(triggered, BTreeSet::from([id(plugin)]));
    world.manager.activate(&id(plugin)).expect("activate");
    for expected in 1..=3 {
        assert_eq!(
            world.call(plugin, "counter.increment").expect("increment"),
            json!(expected)
        );
    }

    applied(&world.update(sample, "1.1.0"));
    assert_eq!(world.version(plugin), "1.1.0");
    assert_eq!(world.state(plugin), Some(PluginState::Active));
    assert_eq!(world.call(plugin, "counter.get").expect("get"), json!(3));

    applied(
        &world
            .manager
            .rollback(&world.dirs, &world.journal, &id(plugin))
            .expect("rollback"),
    );
    assert_eq!(world.version(plugin), "1.0.0");
    assert_eq!(world.call(plugin, "counter.get").expect("get"), json!(3));
    assert_eq!(
        world.dirs.rollbacks(&id(plugin)),
        vec![world.dirs.rollback_of(&id(plugin), &version("1.1.0"))]
    );

    // Unloading leaves nothing behind: a leak would end in PendingRestart.
    applied(&world.manager.unload(&id(plugin)).expect("unload"));
    assert_eq!(world.state(plugin), Some(PluginState::Unloaded));
    assert!(world.manager.running_ids().is_empty());
    world.manager.activate(&id(plugin)).expect("reactivate");
    assert_eq!(world.call(plugin, "counter.get").expect("get"), json!(0));

    applied(&world.manager.uninstall(&id(plugin)).expect("uninstall"));
    assert_eq!(world.state(plugin), None);
    assert!(world.journal.pending().expect("journal").is_empty());
}

#[test]
fn the_wasm_sample_goes_through_the_hot_lifecycle() {
    hot_lifecycle(counter_wasm(), WASM);
}

#[test]
fn the_process_sample_goes_through_the_hot_lifecycle() {
    hot_lifecycle(counter_process(), PROCESS);
}

#[test]
fn repeated_traps_quarantine_the_wasm_sample() {
    let world = World::new(CrashPolicy {
        window: Duration::from_secs(60),
        max_failures: 2,
    });
    world.install(counter_wasm());
    world.manager.activate(&id(WASM)).expect("activate");
    for _ in 0..3 {
        let error = world.call(WASM, "counter.trap").expect_err("trap");
        assert_eq!(error.code(), "wasm.trap");
    }
    world.wait_for(WASM, PluginState::Quarantined, || {});
    let problem = world
        .manager
        .plugins()
        .get(&id(WASM))
        .and_then(|record| record.problem)
        .expect("problem");
    assert_eq!(problem.code(), "plugin.quarantine.repeated-failures");
    assert!(world.manager.instance(&id(WASM)).is_none());

    world.manager.restore(&id(WASM)).expect("restore");
    world.manager.activate(&id(WASM)).expect("activate");
    assert_eq!(
        world.call(WASM, "counter.increment").expect("call"),
        json!(1)
    );
}

#[test]
fn a_process_sample_that_keeps_crashing_is_quarantined() {
    let world = World::new(CrashPolicy::default());
    world.install(counter_process());
    world.manager.activate(&id(PROCESS)).expect("activate");
    world.wait_for(PROCESS, PluginState::Quarantined, || {
        if let Some(instance) = world.manager.instance(&id(PROCESS)) {
            let _ = instance.handle_command("counter.crash", &Value::Null);
        }
    });
    let problem = world
        .manager
        .plugins()
        .get(&id(PROCESS))
        .and_then(|record| record.problem)
        .expect("problem");
    assert!(
        matches!(
            problem.code(),
            "process.restart.exhausted" | "plugin.quarantine.repeated-failures"
        ),
        "{problem}"
    );
}

#[test]
fn a_native_update_completes_at_the_next_start() {
    let world = World::new(CrashPolicy::default());
    let plugin = id(NATIVE);
    let manifest = |version: &str| {
        format!(
            "schema = 1\n[plugin]\nid = \"{NATIVE}\"\nname = \"plugin.counter-native.name\"\nversion = \"{version}\"\nruntime = \"native\"\n"
        )
    };
    let live = world.dirs.live(&plugin);
    fs::create_dir_all(&live).expect("live");
    fs::write(live.join("plugin.toml"), manifest("1.0.0")).expect("manifest");
    world
        .manager
        .plugins()
        .register(
            Manifest::parse(&manifest("1.0.0")).expect("manifest"),
            live.clone(),
            Origin::Bundled,
            BTreeSet::from([InstallReason::Explicit]),
            false,
        )
        .expect("register");
    world.manager.sync();
    world.manager.activate(&plugin).expect("activate");

    // The new version is staged, but a native plugin cannot be swapped while it runs.
    let staged = world.dirs.staged_of(&plugin, &version("1.1.0"));
    fs::create_dir_all(&staged).expect("staged");
    fs::write(staged.join("plugin.toml"), manifest("1.1.0")).expect("manifest");
    let outcome = world
        .manager
        .update(Manifest::parse(&manifest("1.1.0")).expect("manifest"), live)
        .expect("update");
    let ChangeOutcome::RestartRequired { reasons } = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(reasons[0].code(), "plugin.dynamic.native-runtime");
    assert_eq!(world.version(NATIVE), "1.0.0");
    world
        .journal
        .prepare(PendingAction {
            id: plugin.clone(),
            op: PendingOp::Update {
                from: version("1.0.0"),
                to: version("1.1.0"),
                staged: PathBuf::from(format!("staging/{NATIVE}@1.1.0")),
            },
        })
        .expect("journal");
    assert!(
        world
            .journal
            .pending_for(&plugin)
            .expect("pending")
            .is_some()
    );

    // The next start applies the journal before loading plugins.
    let report = apply_pending(&world.dirs).expect("apply");
    assert_eq!(report.committed.len(), 1, "{:?}", report.rolled_back);
    let installed =
        fs::read_to_string(world.dirs.live(&plugin).join("plugin.toml")).expect("installed");
    let installed = Manifest::parse(&installed).expect("manifest");
    assert_eq!(installed.plugin.version, version("1.1.0"));
    assert_eq!(
        world.dirs.rollbacks(&plugin),
        vec![world.dirs.rollback_of(&plugin, &version("1.0.0"))]
    );
}
