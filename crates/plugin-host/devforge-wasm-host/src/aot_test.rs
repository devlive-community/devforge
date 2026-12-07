use std::collections::BTreeSet;
use std::fs;
use std::sync::Arc;

use devforge_base::PluginId;
use serde_json::json;

use super::{AotCache, CacheOutcome};
use crate::fixture::hello_plugin;
use crate::{Capabilities, Limits, Unsupported, WasmEngine};

fn runs(engine: &WasmEngine, component: &wasmtime::component::Component) {
    let plugin = engine
        .instantiate(
            PluginId::parse("org.devlive.devforge.hello").expect("id"),
            component,
            Arc::new(Unsupported),
            Limits::default(),
            Capabilities::none(),
        )
        .expect("instantiate");
    plugin.activate().expect("activate");
    plugin
        .handle_command("hello.echo", &json!({ "n": 1 }))
        .expect("command");
}

fn files(cache: &AotCache) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(cache.dir())
        .map(|listing| {
            listing
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

#[test]
fn compiles_once_and_loads_from_the_cache() {
    let dir = tempfile::tempdir().expect("temp");
    let cache = AotCache::under(dir.path());
    let engine = WasmEngine::new().expect("engine");
    let key = AotCache::key(&engine, hello_plugin());

    let (component, outcome) = cache.compile(&engine, hello_plugin()).expect("compile");
    assert_eq!(outcome, CacheOutcome::Compiled);
    runs(&engine, &component);
    assert_eq!(files(&cache), [format!("{key}.cwasm")]);

    // Another engine with the same configuration, as after a restart.
    let restarted = WasmEngine::new().expect("engine");
    assert_eq!(AotCache::key(&restarted, hello_plugin()), key);
    let (component, outcome) = cache.compile(&restarted, hello_plugin()).expect("load");
    assert_eq!(outcome, CacheOutcome::Hit);
    runs(&restarted, &component);
}

#[test]
fn a_damaged_entry_is_compiled_again() {
    let dir = tempfile::tempdir().expect("temp");
    let cache = AotCache::under(dir.path());
    let engine = WasmEngine::new().expect("engine");
    cache.compile(&engine, hello_plugin()).expect("compile");
    let path = cache
        .dir()
        .join(format!("{}.cwasm", AotCache::key(&engine, hello_plugin())));
    let mut data = fs::read(&path).expect("read");
    let last = data.len() - 1;
    data[last] ^= 0xff;
    fs::write(&path, data).expect("damage");

    let (component, outcome) = cache.compile(&engine, hello_plugin()).expect("again");
    assert_eq!(outcome, CacheOutcome::Compiled);
    runs(&engine, &component);
    assert_eq!(
        cache.compile(&engine, hello_plugin()).expect("hit").1,
        CacheOutcome::Hit
    );
}

#[test]
fn invalid_components_are_refused_and_unused_entries_removed() {
    let dir = tempfile::tempdir().expect("temp");
    let cache = AotCache::under(dir.path());
    let engine = WasmEngine::new().expect("engine");
    let error = cache.compile(&engine, b"not wasm").expect_err("invalid");
    assert_eq!(error.code(), "wasm.component.invalid");
    assert!(files(&cache).is_empty());

    cache.compile(&engine, hello_plugin()).expect("compile");
    fs::write(cache.dir().join(".tmp-1-1"), b"x").expect("leftover");
    fs::write(cache.dir().join("old-0000.cwasm"), b"x").expect("old");
    let keep = BTreeSet::from([AotCache::key(&engine, hello_plugin())]);
    assert_eq!(cache.retain(&keep).expect("retain"), 2);
    assert_eq!(files(&cache).len(), 1);
    assert_eq!(cache.retain(&BTreeSet::new()).expect("all"), 1);
    assert!(files(&cache).is_empty());
}
