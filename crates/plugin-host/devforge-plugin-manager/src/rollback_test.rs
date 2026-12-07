use std::fs;
use std::path::Path;

use semver::Version;

use super::super::tests::{World, id, manifest};
use super::kept_version;
use crate::{ChangeOutcome, Journal, PendingOp, PluginDirs, PluginState};

fn write_plugin(dir: &Path, version: &str, extra: &str) {
    fs::create_dir_all(dir).expect("mkdir");
    let text = manifest("maven", version, extra, "")
        .to_toml()
        .expect("toml");
    fs::write(dir.join("plugin.toml"), text).expect("write");
}

fn version(text: &str) -> Version {
    Version::parse(text).expect("version")
}

fn on_disk(dir: &Path) -> String {
    let text = fs::read_to_string(dir.join("plugin.toml")).expect("read");
    devforge_plugin_manifest::Manifest::parse(&text)
        .expect("parse")
        .plugin
        .version
        .to_string()
}

struct Setup {
    _dir: tempfile::TempDir,
    dirs: PluginDirs,
    journal: Journal,
    world: World,
}

/// maven 1.1.0 installed and running, 1.0.0 kept.
fn setup(extra: &str) -> Setup {
    let dir = tempfile::tempdir().expect("tempdir");
    let dirs = PluginDirs::under(dir.path());
    let journal = Journal::new(dirs.journal());
    write_plugin(&dirs.live(&id("maven")), "1.1.0", extra);
    write_plugin(
        &dirs.rollback_of(&id("maven"), &version("1.0.0")),
        "1.0.0",
        extra,
    );
    let world = World::new();
    Setup {
        _dir: dir,
        dirs,
        journal,
        world,
    }
}

#[test]
fn finds_the_kept_version() {
    let s = setup("");
    let kept = kept_version(&s.dirs, &id("maven")).expect("kept");
    assert_eq!(kept.manifest.plugin.version, version("1.0.0"));
    assert!(kept_version(&s.dirs, &id("gradle")).is_none());
    // A kept directory of another plugin under this name is ignored.
    fs::remove_dir_all(&kept.dir).expect("rm");
    fs::create_dir_all(&kept.dir).expect("mkdir");
    fs::write(
        kept.dir.join("plugin.toml"),
        manifest("gradle", "1.0.0", "", "").to_toml().expect("toml"),
    )
    .expect("write");
    assert!(kept_version(&s.dirs, &id("maven")).is_none());
}

#[test]
fn rolls_back_at_once_and_keeps_the_newer_version() {
    let s = setup("");
    s.world.install(manifest("maven", "1.1.0", "", ""));
    s.world.manager.activate(&id("maven")).expect("activate");
    s.world.runtime.take_log();

    let outcome = s
        .world
        .manager
        .rollback(&s.dirs, &s.journal, &id("maven"))
        .expect("rollback");
    assert!(
        matches!(outcome, ChangeOutcome::Applied { .. }),
        "{outcome:?}"
    );
    let record = s.world.manager.plugins().get(&id("maven")).expect("record");
    assert_eq!(record.manifest.plugin.version, version("1.0.0"));
    assert_eq!(record.location, s.dirs.live(&id("maven")));
    assert_eq!(s.world.state("maven"), Some(PluginState::Active));
    assert_eq!(on_disk(&s.dirs.live(&id("maven"))), "1.0.0");
    assert_eq!(
        s.dirs.rollbacks(&id("maven")),
        vec![s.dirs.rollback_of(&id("maven"), &version("1.1.0"))]
    );
    assert!(s.journal.pending().expect("pending").is_empty());

    // Rolling back again returns to the newer version.
    s.world
        .manager
        .rollback(&s.dirs, &s.journal, &id("maven"))
        .expect("again");
    assert_eq!(on_disk(&s.dirs.live(&id("maven"))), "1.1.0");
}

#[test]
fn a_plugin_that_needs_a_restart_rolls_back_at_the_next_start() {
    let s = setup("dynamic = false");
    s.world
        .manager
        .plugins()
        .register(
            manifest("maven", "1.1.0", "dynamic = false", ""),
            s.dirs.live(&id("maven")),
            crate::Origin::User,
            [crate::InstallReason::Explicit].into(),
            false,
        )
        .expect("register");
    s.world.manager.sync();

    let outcome = s
        .world
        .manager
        .rollback(&s.dirs, &s.journal, &id("maven"))
        .expect("rollback");
    let ChangeOutcome::RestartRequired { reasons } = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(reasons[0].code(), "plugin.dynamic.opted-out");
    // Nothing moved; the journal holds the rollback.
    assert_eq!(on_disk(&s.dirs.live(&id("maven"))), "1.1.0");
    let pending = s.journal.pending().expect("pending");
    assert_eq!(
        pending[0].action.op,
        PendingOp::Rollback {
            from: version("1.1.0"),
            to: version("1.0.0"),
        }
    );
}

#[test]
fn without_a_kept_version_there_is_nothing_to_roll_back() {
    let s = setup("");
    fs::remove_dir_all(s.dirs.rollback()).expect("rm");
    s.world.install(manifest("maven", "1.1.0", "", ""));
    let error = s
        .world
        .manager
        .rollback(&s.dirs, &s.journal, &id("maven"))
        .expect_err("none");
    assert_eq!(error.code(), "plugin.rollback.none");
}
