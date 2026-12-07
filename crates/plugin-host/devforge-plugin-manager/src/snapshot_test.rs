use std::fs;
use std::path::Path;

use devforge_base::PluginId;

use super::{invalidate_snapshot, load_installed, scan_installed};
use crate::layout::PluginDirs;

fn id(name: &str) -> PluginId {
    PluginId::parse(&format!("org.devlive.devforge.{name}")).expect("id")
}

fn write_plugin(dirs: &PluginDirs, name: &str, version: &str) {
    let dir = dirs.live(&id(name));
    fs::create_dir_all(&dir).expect("dir");
    fs::write(
        dir.join("plugin.toml"),
        format!(
            "schema = 1\n[plugin]\nid = \"org.devlive.devforge.{name}\"\nname = \"plugin.{name}.name\"\nversion = \"{version}\"\n[compatibility]\nplatform = \"^1.0\"\n[activation]\non = [\"command:{name}.*\"]\n"
        ),
    )
    .expect("manifest");
}

fn ids(found: &super::InstalledPlugins) -> Vec<String> {
    found
        .plugins
        .iter()
        .map(|p| format!("{}@{}", p.manifest.id(), p.manifest.plugin.version))
        .collect()
}

fn setup() -> (tempfile::TempDir, PluginDirs) {
    let temp = tempfile::tempdir().expect("temp");
    let dirs = PluginDirs::under(temp.path());
    (temp, dirs)
}

#[test]
fn reads_plugin_directories_and_reports_bad_ones() {
    let (_temp, dirs) = setup();
    write_plugin(&dirs, "maven", "1.0.0");
    write_plugin(&dirs, "gradle", "2.0.0");
    // Not plugin directories: staging, hidden directories, files.
    fs::create_dir_all(dirs.staging().join("x")).expect("staging");
    fs::create_dir_all(dirs.rollback()).expect("rollback");
    fs::write(dirs.journal(), "").expect("journal");
    // A directory named after one plugin holding another.
    let wrong = dirs.live(&id("lombok"));
    fs::create_dir_all(&wrong).expect("dir");
    fs::copy(
        dirs.live(&id("maven")).join("plugin.toml"),
        wrong.join("plugin.toml"),
    )
    .expect("copy");
    // A broken manifest.
    let broken = dirs.live(&id("broken"));
    fs::create_dir_all(&broken).expect("dir");
    fs::write(broken.join("plugin.toml"), "schema = 1\n").expect("broken");

    let found = scan_installed(&dirs).expect("scan");
    assert_eq!(
        ids(&found),
        [
            "org.devlive.devforge.gradle@2.0.0",
            "org.devlive.devforge.maven@1.0.0"
        ]
    );
    let codes: Vec<&str> = found.problems.iter().map(|p| p.code()).collect();
    assert_eq!(
        codes,
        ["plugin.installed.invalid", "plugin.installed.id-mismatch"]
    );
    assert_eq!(found.plugins[1].location, dirs.live(&id("maven")));
}

#[test]
fn uses_the_snapshot_until_a_plugin_changes() {
    let (_temp, dirs) = setup();
    assert_eq!(load_installed(&dirs).expect("empty"), Default::default());
    assert!(!dirs.snapshot().exists());

    write_plugin(&dirs, "maven", "1.0.0");
    let first = load_installed(&dirs).expect("first");
    assert!(!first.from_snapshot);
    assert!(dirs.snapshot().exists());

    let second = load_installed(&dirs).expect("second");
    assert!(second.from_snapshot);
    assert_eq!(second.plugins, first.plugins);

    // An update rewrites the manifest.
    write_plugin(&dirs, "maven", "1.10.0");
    let updated = load_installed(&dirs).expect("updated");
    assert!(!updated.from_snapshot);
    assert_eq!(ids(&updated), ["org.devlive.devforge.maven@1.10.0"]);

    // A new plugin and a removed one.
    write_plugin(&dirs, "gradle", "1.0.0");
    assert!(!load_installed(&dirs).expect("added").from_snapshot);
    fs::remove_dir_all(dirs.live(&id("maven"))).expect("remove");
    let removed = load_installed(&dirs).expect("removed");
    assert!(!removed.from_snapshot);
    assert_eq!(ids(&removed), ["org.devlive.devforge.gradle@1.0.0"]);
    assert!(load_installed(&dirs).expect("again").from_snapshot);

    invalidate_snapshot(&dirs).expect("invalidate");
    invalidate_snapshot(&dirs).expect("twice");
    assert!(!load_installed(&dirs).expect("after").from_snapshot);
}

#[test]
fn a_damaged_snapshot_is_ignored() {
    let (_temp, dirs) = setup();
    write_plugin(&dirs, "maven", "1.0.0");
    load_installed(&dirs).expect("first");
    fs::write(dirs.snapshot(), "{not json").expect("damage");
    let found = load_installed(&dirs).expect("rescan");
    assert!(!found.from_snapshot);
    assert_eq!(ids(&found), ["org.devlive.devforge.maven@1.0.0"]);
    assert!(Path::new(&dirs.snapshot()).exists());
    assert!(load_installed(&dirs).expect("again").from_snapshot);
}
