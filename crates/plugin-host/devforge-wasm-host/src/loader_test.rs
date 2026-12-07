use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::sync::Arc;

use devforge_ext::Scope;
use devforge_plugin_manager::{Origin, PluginLoader, PluginRecord, PluginState};
use devforge_plugin_manifest::Manifest;
use serde_json::{Value, json};

use crate::fixture::hello_plugin;
use crate::{Unsupported, WasmEngine, WasmLoader};

fn record(dir: &Path, runtime: &str) -> PluginRecord {
    fs::write(dir.join("plugin.wasm"), hello_plugin()).expect("write");
    let manifest = Manifest::parse(&format!(
        "schema = 1\n[plugin]\nid = \"org.devlive.devforge.hello\"\nname = \"plugin.hello.name\"\nversion = \"1.0.0\"\nruntime = \"{runtime}\"\nentry = \"plugin.wasm\"\n"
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

fn loader() -> WasmLoader {
    WasmLoader::new(WasmEngine::new().expect("engine"), Arc::new(Unsupported))
}

#[test]
fn loads_and_calls_a_plugin() {
    let dir = tempfile::tempdir().expect("tempdir");
    let scope = Scope::root("test");
    let instance = loader()
        .load(&record(dir.path(), "wasm"), &scope)
        .expect("load");
    instance.activate().expect("activate");
    assert_eq!(
        instance
            .handle_command("hello.echo", &json!(1))
            .expect("echo"),
        json!({ "echo": 1 })
    );
    for expected in [1, 2] {
        assert_eq!(
            instance
                .call_extension("counter", "increment", &Value::Null)
                .expect("increment"),
            json!(expected)
        );
    }
    assert_eq!(instance.export_state().expect("export"), Some(json!(2)));
    instance.import_state(&json!(40)).expect("import");
    assert_eq!(
        instance
            .call_extension("counter", "increment", &Value::Null)
            .expect("increment"),
        json!(41)
    );
    instance.deactivate().expect("deactivate");
    drop(instance);
    assert!(scope.dispose().leaks.is_empty());
}

#[test]
fn a_trap_fails_one_call_and_the_next_gets_a_fresh_instance() {
    let dir = tempfile::tempdir().expect("tempdir");
    let instance = loader()
        .load(&record(dir.path(), "wasm"), &Scope::root("test"))
        .expect("load");
    instance.activate().expect("activate");
    instance
        .call_extension("counter", "increment", &Value::Null)
        .expect("increment");
    let error = instance
        .handle_command("hello.trap", &Value::Null)
        .expect_err("trap");
    assert_eq!(error.code(), "wasm.trap");
    // The fresh instance starts over.
    assert_eq!(
        instance
            .call_extension("counter", "increment", &Value::Null)
            .expect("increment"),
        json!(1)
    );
    instance.deactivate().expect("deactivate");
}

#[test]
fn refuses_other_runtimes_and_missing_entries() {
    let dir = tempfile::tempdir().expect("tempdir");
    let scope = Scope::root("test");
    let error = loader()
        .load(&record(dir.path(), "process"), &scope)
        .err()
        .expect("mismatch");
    assert_eq!(error.code(), "wasm.runtime.mismatch");
    let record = record(dir.path(), "wasm");
    fs::remove_file(dir.path().join("plugin.wasm")).expect("rm");
    let error = loader().load(&record, &scope).err().expect("missing");
    assert_eq!(error.code(), "wasm.entry.unreadable");
}

#[test]
fn reuses_compiled_components_from_the_aot_cache() {
    let dir = tempfile::tempdir().expect("tempdir");
    let data = tempfile::tempdir().expect("data");
    let cache = Arc::new(crate::AotCache::under(data.path()));
    for _ in 0..2 {
        let scope = Scope::root("test");
        let instance = loader()
            .with_aot_cache(Arc::clone(&cache))
            .load(&record(dir.path(), "wasm"), &scope)
            .expect("load");
        instance.activate().expect("activate");
        instance.deactivate().expect("deactivate");
        drop(instance);
        scope.dispose();
    }
    let entries = fs::read_dir(cache.dir()).expect("cache").count();
    assert_eq!(entries, 1);
}
