use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use devforge_base::{PluginId, Result};
use serde_json::{Value, json};

use super::super::tests::{World, id, manifest};
use super::{PluginSettingsStore, StoredSettings};
use crate::layout::PluginDirs;

#[derive(Default)]
struct MemoryStore(Mutex<BTreeMap<PluginId, StoredSettings>>);

impl MemoryStore {
    fn get(&self, name: &str) -> StoredSettings {
        self.0
            .lock()
            .expect("lock")
            .get(&id(name))
            .cloned()
            .unwrap_or_default()
    }

    fn put(&self, name: &str, version: u32, values: Value) {
        self.0.lock().expect("lock").insert(
            id(name),
            StoredSettings {
                version: Some(version),
                values,
            },
        );
    }
}

impl PluginSettingsStore for MemoryStore {
    fn load(&self, plugin: &PluginId) -> Result<StoredSettings> {
        Ok(self
            .0
            .lock()
            .expect("lock")
            .get(plugin)
            .cloned()
            .unwrap_or_default())
    }

    fn save(&self, plugin: &PluginId, settings: &StoredSettings) -> Result<()> {
        self.0
            .lock()
            .expect("lock")
            .insert(plugin.clone(), settings.clone());
        Ok(())
    }
}

fn maven(version: &str, settings: u32) -> devforge_plugin_manifest::Manifest {
    manifest(
        "maven",
        version,
        "",
        &format!("[settings]\nschema = \"settings.json\"\nversion = {settings}"),
    )
}

fn setup() -> (tempfile::TempDir, PluginDirs, Arc<MemoryStore>, World) {
    let temp = tempfile::tempdir().expect("temp");
    let dirs = PluginDirs::new(temp.path().to_path_buf());
    let store = Arc::new(MemoryStore::default());
    let shared: Arc<dyn PluginSettingsStore> = store.clone();
    let world =
        World::new().with_manager(|manager| manager.with_settings_store(shared, dirs.clone()));
    (temp, dirs, store, world)
}

fn values() -> Value {
    json!({ "user": { "maven.home": "/opt/maven" } })
}

#[test]
fn stamps_first_settings_and_migrates_on_update() {
    let (_temp, dirs, store, world) = setup();
    world.install(maven("1.0.0", 1));
    world.manager.activate(&id("maven")).expect("activate");
    assert_eq!(store.get("maven").version, Some(1));
    store.put("maven", 1, values());

    world
        .manager
        .update(maven("2.0.0", 2), PathBuf::from("/plugins"))
        .expect("update");
    assert_eq!(
        store.get("maven"),
        StoredSettings {
            version: Some(2),
            values: json!({ "migrated": [1, 2], "from": values() }),
        }
    );
    assert!(
        world
            .runtime
            .take_log()
            .contains(&"migrate maven@2.0.0 1->2".to_string())
    );
    // What version 1 had is kept for a later downgrade.
    let snapshot =
        std::fs::read(dirs.settings_snapshot(&id("maven"), &"1.0.0".parse().expect("v")))
            .expect("snapshot");
    let snapshot: StoredSettings = serde_json::from_slice(&snapshot).expect("parse");
    assert_eq!(snapshot.version, Some(1));
    assert_eq!(snapshot.values, values());
    assert!(world.manager.take_settings_problems().is_empty());

    // Rolling back restores it.
    world
        .manager
        .update(maven("1.0.0", 1), PathBuf::from("/plugins"))
        .expect("rollback");
    assert_eq!(store.get("maven").version, Some(1));
    assert_eq!(store.get("maven").values, values());
}

#[test]
fn a_failed_migration_keeps_the_old_settings_and_is_reported() {
    let (_temp, _dirs, store, world) = setup();
    world.install(maven("1.0.0", 1));
    store.put("maven", 1, values());
    world
        .runtime
        .script
        .lock()
        .expect("lock")
        .fail_migration
        .insert("maven@2.0.0".to_string());
    world
        .manager
        .update(maven("2.0.0", 2), PathBuf::from("/plugins"))
        .expect("update");
    // Not running at update time: migration waits for activation, which still succeeds.
    world.manager.activate(&id("maven")).expect("activate");
    assert_eq!(store.get("maven").version, Some(1));
    assert_eq!(store.get("maven").values, values());
    let problems = world.manager.take_settings_problems();
    assert_eq!(problems.len(), 1);
    assert_eq!(problems[0].code(), "plugin.settings.migration-failed");
    assert_eq!(
        problems[0].cause().map(|c| c.code()),
        Some("test.migration.refused")
    );
}

#[test]
fn a_downgrade_without_snapshot_leaves_settings_alone() {
    let (_temp, _dirs, store, world) = setup();
    world.install(maven("1.0.0", 1));
    store.put("maven", 3, values());
    world.manager.activate(&id("maven")).expect("activate");
    assert_eq!(store.get("maven").version, Some(3));
    let problems = world.manager.take_settings_problems();
    assert_eq!(problems[0].code(), "plugin.settings.downgrade-unavailable");
}

#[test]
fn plugins_without_settings_or_a_store_are_left_alone() {
    let (_temp, _dirs, store, world) = setup();
    world.install(manifest("gradle", "1.0.0", "", ""));
    world.manager.activate(&id("gradle")).expect("activate");
    assert_eq!(store.get("gradle"), StoredSettings::default());

    let plain = World::new();
    plain.install(maven("1.0.0", 1));
    plain.manager.activate(&id("maven")).expect("activate");
    assert!(plain.manager.take_settings_problems().is_empty());
}
