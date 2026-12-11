use std::fs;
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};

use devforge_base::PluginId;
use devforge_plugin_manager::Origin;
use devforge_plugin_manifest::Manifest;

use super::{
    SAFE_MODE_AFTER, SafeReason, Sentinel, StartupMode, StartupOptions, loads_in_safe_mode,
};

fn id(name: &str) -> PluginId {
    PluginId::parse(&format!("org.devlive.devforge.{name}")).expect("id")
}

fn path() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = Sentinel::path_under(dir.path());
    (dir, path)
}

fn begin(path: &Path) -> (Sentinel, super::StartupCheck) {
    Sentinel::begin(path.to_path_buf(), StartupOptions::default()).expect("begin")
}

#[test]
fn a_first_start_is_normal() {
    let (_dir, path) = path();
    let (_sentinel, check) = begin(&path);
    assert_eq!(check.mode, StartupMode::Normal);
    assert_eq!(check.failed_starts, 0);
    assert_eq!(check.suspect, None);
}

#[test]
fn a_finished_start_leaves_a_clean_record() {
    let (_dir, path) = path();
    let (sentinel, _) = begin(&path);
    sentinel.loading(Some(&id("maven"))).expect("loading");
    sentinel.finish().expect("finish");
    // Changes after the start completed do not count.
    sentinel.loading(Some(&id("gradle"))).expect("loading");
    drop(sentinel);
    let (_sentinel, check) = begin(&path);
    assert_eq!(check.mode, StartupMode::Normal);
    assert_eq!(check.failed_starts, 0);
    assert_eq!(check.suspect, None);
}

#[test]
fn an_unfinished_start_names_the_plugin_it_was_loading() {
    let (_dir, path) = path();
    let (sentinel, _) = begin(&path);
    sentinel.loading(Some(&id("maven"))).expect("loading");
    drop(sentinel); // the process died here
    let (sentinel, check) = begin(&path);
    assert_eq!(check.mode, StartupMode::Normal);
    assert_eq!(check.failed_starts, 1);
    assert_eq!(check.suspect, Some(id("maven")));

    // A second failure in a row switches to safe mode.
    sentinel.loading(None).expect("loaded");
    drop(sentinel);
    let (sentinel, check) = begin(&path);
    assert_eq!(check.failed_starts, SAFE_MODE_AFTER);
    assert_eq!(check.mode, StartupMode::Safe(SafeReason::RepeatedFailures));
    assert_eq!(check.suspect, None);

    // Once a start completes, the count starts over.
    sentinel.finish().expect("finish");
    drop(sentinel);
    assert_eq!(begin(&path).1.mode, StartupMode::Normal);
}

#[test]
fn safe_mode_can_be_requested() {
    let (_dir, path) = path();
    let (_sentinel, check) =
        Sentinel::begin(path, StartupOptions { safe_mode: true }).expect("begin");
    assert_eq!(check.mode, StartupMode::Safe(SafeReason::Requested));
    assert!(check.mode.is_safe());
}

#[test]
fn a_second_instance_is_refused() {
    let (_dir, path) = path();
    let (_sentinel, _) = begin(&path);
    let error = Sentinel::begin(path, StartupOptions::default()).expect_err("locked");
    assert_eq!(error.code(), "bootstrap.startup.running");
}

#[test]
fn a_torn_record_counts_as_a_failed_start() {
    let (_dir, path) = path();
    fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    fs::write(&path, b"{\"phase\":\"star").expect("write");
    let (_sentinel, check) = begin(&path);
    assert_eq!(check.failed_starts, 1);
    assert_eq!(check.mode, StartupMode::Normal);
}

#[test]
fn the_record_is_rewritten_in_place() {
    let (_dir, path) = path();
    let (sentinel, _) = begin(&path);
    sentinel
        .loading(Some(&id("a-plugin-with-a-long-name")))
        .expect("loading");
    sentinel.loading(Some(&id("b"))).expect("loading");
    let mut locked_file = sentinel.file.lock().expect("locked file");
    locked_file.rewind().expect("rewind");
    let mut text = String::new();
    locked_file.read_to_string(&mut text).expect("read");
    let value: serde_json::Value = serde_json::from_str(&text).expect("json");
    assert_eq!(
        value,
        serde_json::json!({"phase": "starting", "failures": 0, "loading": "org.devlive.devforge.b"})
    );
}

fn manifest(extra: &str) -> Manifest {
    Manifest::parse(&format!(
        "schema = 1\n[plugin]\nid = \"org.devlive.devforge.x\"\nname = \"plugin.x.name\"\nversion = \"1.0.0\"\n{extra}"
    ))
    .expect("manifest")
}

#[test]
fn safe_mode_loads_only_bundled_plugins_without_third_party_code() {
    let declarative = manifest("");
    let native = manifest("runtime = \"native\"\n");
    let wasm = manifest("runtime = \"wasm\"\nentry = \"plugin.wasm\"\n");
    assert!(loads_in_safe_mode(&declarative, Origin::Bundled));
    assert!(loads_in_safe_mode(&native, Origin::Bundled));
    assert!(!loads_in_safe_mode(&wasm, Origin::Bundled));
    assert!(!loads_in_safe_mode(&native, Origin::User));
    assert!(!loads_in_safe_mode(&declarative, Origin::User));
}
