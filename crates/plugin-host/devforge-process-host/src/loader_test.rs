use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use devforge_ext::Scope;
use devforge_plugin_manager::{Origin, PluginLoader, PluginRecord, PluginState};
use devforge_plugin_manifest::Manifest;
use serde_json::{Value, json};

use crate::fixture::echo_plugin;
use crate::{NoHost, ProcessLoader, RestartPolicy};

fn record() -> PluginRecord {
    let program = echo_plugin();
    let dir = program.parent().expect("dir");
    let entry = program.file_name().expect("name").to_string_lossy();
    let manifest = Manifest::parse(&format!(
        "schema = 1\n[plugin]\nid = \"org.devlive.devforge.echo\"\nname = \"plugin.echo.name\"\nversion = \"1.0.0\"\nruntime = \"process\"\nentry = \"{entry}\"\n"
    ))
    .expect("manifest");
    PluginRecord {
        manifest: Arc::new(manifest),
        location: dir.to_path_buf(),
        origin: Origin::User,
        reasons: BTreeSet::new(),
        state: PluginState::Resolved,
        pinned: false,
        problem: None,
    }
}

fn loader() -> ProcessLoader {
    ProcessLoader::new(Arc::new(NoHost)).with_policy(RestartPolicy {
        initial_delay: Duration::from_millis(20),
        max_delay: Duration::from_millis(80),
        window: Duration::from_secs(60),
        max_crashes: 3,
    })
}

#[test]
fn runs_a_process_plugin_until_deactivated() {
    let scope = Scope::root("test");
    let instance = loader().load(&record(), &scope).expect("load");
    instance.activate().expect("activate");
    assert_eq!(
        instance
            .handle_command("echo", &json!([1, 2]))
            .expect("echo"),
        json!([1, 2])
    );
    instance.import_state(&json!({ "n": 7 })).expect("import");
    assert_eq!(
        instance.export_state().expect("export"),
        Some(json!({ "n": 7 }))
    );
    instance.deactivate().expect("deactivate");
    let error = instance
        .handle_command("echo", &Value::Null)
        .expect_err("stopped");
    assert_eq!(error.code(), "process.stopped");
    drop(instance);
    assert!(scope.dispose().leaks.is_empty());
}

#[test]
fn a_restarted_process_is_activated_before_its_next_call() {
    let instance = loader()
        .load(&record(), &Scope::root("test"))
        .expect("load");
    instance.activate().expect("activate");
    instance.import_state(&json!("before")).expect("import");
    assert!(instance.handle_command("crash", &Value::Null).is_err());
    let deadline = Instant::now() + Duration::from_secs(10);
    let answer = loop {
        match instance.handle_command("echo", &json!("again")) {
            Ok(answer) => break answer,
            Err(error) => {
                assert!(Instant::now() < deadline, "no restart: {error}");
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    };
    assert_eq!(answer, json!("again"));
    // The new process started without the old one's state.
    assert_eq!(instance.export_state().expect("export"), None);
    instance.deactivate().expect("deactivate");
}

#[test]
fn refuses_a_missing_executable() {
    let mut record = record();
    record.location = Path::new("/nonexistent").to_path_buf();
    let error = loader()
        .load(&record, &Scope::root("test"))
        .err()
        .expect("missing");
    assert_eq!(error.code(), "process.entry.missing");
}
