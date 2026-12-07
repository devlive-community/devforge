use std::fs;
use std::path::{Path, PathBuf};

use devforge_base::PluginId;
use devforge_plugin_manager::{Journal, PendingAction, PendingOp, PluginDirs, TxState};
use semver::Version;

use super::apply_pending;

const NAME: &str = "org.devlive.devforge.maven";

fn id() -> PluginId {
    PluginId::parse(NAME).expect("id")
}

fn version(text: &str) -> Version {
    Version::parse(text).expect("version")
}

fn setup() -> (tempfile::TempDir, PluginDirs) {
    let dir = tempfile::tempdir().expect("tempdir");
    let dirs = PluginDirs::under(dir.path());
    (dir, dirs)
}

/// Writes a plugin directory holding a manifest for `plugin` at `version`.
fn plugin_at(dir: &Path, plugin: &str, version: &str) {
    fs::create_dir_all(dir).expect("mkdir");
    fs::write(
        dir.join("plugin.toml"),
        format!(
            "schema = 1\n[plugin]\nid = \"{plugin}\"\nname = \"plugin.maven.name\"\nversion = \"{version}\"\n"
        ),
    )
    .expect("manifest");
}

fn staged(dirs: &PluginDirs, version: &str) -> PathBuf {
    let relative = PathBuf::from(format!("staging/{NAME}@{version}"));
    plugin_at(&dirs.root().join(&relative), NAME, version);
    relative
}

fn installed_version(dirs: &PluginDirs) -> Option<String> {
    let text = fs::read_to_string(dirs.live(&id()).join("plugin.toml")).ok()?;
    let line = text.lines().find(|line| line.starts_with("version"))?;
    Some(line.split('"').nth(1)?.to_string())
}

fn prepare(dirs: &PluginDirs, op: PendingOp) -> String {
    let journal = Journal::new(dirs.journal());
    let (tx, _) = journal
        .prepare(PendingAction { id: id(), op })
        .expect("prepare");
    tx.txid
}

fn update(dirs: &PluginDirs, from: &str, to: &str) -> PendingOp {
    PendingOp::Update {
        from: version(from),
        to: version(to),
        staged: staged(dirs, to),
    }
}

#[test]
fn nothing_pending_is_a_no_op() {
    let (_dir, dirs) = setup();
    let report = apply_pending(&dirs).expect("apply");
    assert!(report.committed.is_empty() && report.rolled_back.is_empty());
    assert_eq!(report.cleaned, 0);
    assert!(!dirs.journal().exists());
}

#[test]
fn installs_a_staged_plugin() {
    let (_dir, dirs) = setup();
    let op = PendingOp::Install {
        staged: staged(&dirs, "1.0.0"),
    };
    let txid = prepare(&dirs, op);
    let report = apply_pending(&dirs).expect("apply");
    assert_eq!(report.committed.len(), 1);
    assert_eq!(report.committed[0].txid, txid);
    assert_eq!(report.committed[0].state, TxState::Committed);
    assert_eq!(installed_version(&dirs).as_deref(), Some("1.0.0"));
    assert!(!dirs.staging().join(format!("{NAME}@1.0.0")).exists());
    // Everything finished, so the journal is gone.
    assert!(!dirs.journal().exists());
}

#[test]
fn update_keeps_only_the_replaced_version() {
    let (_dir, dirs) = setup();
    plugin_at(&dirs.live(&id()), NAME, "1.4.1");
    plugin_at(&dirs.rollback_of(&id(), &version("1.3.0")), NAME, "1.3.0");
    let op = update(&dirs, "1.4.1", "1.4.2");
    prepare(&dirs, op);
    let report = apply_pending(&dirs).expect("apply");
    assert_eq!(report.committed.len(), 1, "{:?}", report.rolled_back);
    assert_eq!(installed_version(&dirs).as_deref(), Some("1.4.2"));
    assert_eq!(
        dirs.rollbacks(&id()),
        vec![dirs.rollback_of(&id(), &version("1.4.1"))]
    );
}

#[test]
fn resumes_an_update_interrupted_after_the_rename() {
    let (_dir, dirs) = setup();
    plugin_at(&dirs.live(&id()), NAME, "1.4.1");
    let op = update(&dirs, "1.4.1", "1.4.2");
    let txid = prepare(&dirs, op);
    Journal::new(dirs.journal())
        .mark(&txid, TxState::Applying)
        .expect("mark");
    // The previous start moved both directories, then lost power before committing.
    fs::create_dir_all(dirs.rollback()).expect("mkdir");
    fs::rename(dirs.live(&id()), dirs.rollback_of(&id(), &version("1.4.1"))).expect("aside");
    fs::rename(
        dirs.staging().join(format!("{NAME}@1.4.2")),
        dirs.live(&id()),
    )
    .expect("rename");

    let report = apply_pending(&dirs).expect("apply");
    assert_eq!(report.committed.len(), 1, "{:?}", report.rolled_back);
    assert_eq!(installed_version(&dirs).as_deref(), Some("1.4.2"));
}

#[test]
fn resumes_an_update_interrupted_before_the_rename() {
    let (_dir, dirs) = setup();
    plugin_at(&dirs.live(&id()), NAME, "1.4.1");
    let op = update(&dirs, "1.4.1", "1.4.2");
    let txid = prepare(&dirs, op);
    Journal::new(dirs.journal())
        .mark(&txid, TxState::Applying)
        .expect("mark");
    fs::create_dir_all(dirs.rollback()).expect("mkdir");
    fs::rename(dirs.live(&id()), dirs.rollback_of(&id(), &version("1.4.1"))).expect("aside");

    let report = apply_pending(&dirs).expect("apply");
    assert_eq!(report.committed.len(), 1, "{:?}", report.rolled_back);
    assert_eq!(installed_version(&dirs).as_deref(), Some("1.4.2"));
}

#[test]
fn rolls_back_a_staged_version_that_does_not_match() {
    let (_dir, dirs) = setup();
    plugin_at(&dirs.live(&id()), NAME, "1.4.1");
    let relative = staged(&dirs, "1.4.2");
    // The journal promises 1.5.0 but the staged directory holds 1.4.2.
    prepare(
        &dirs,
        PendingOp::Update {
            from: version("1.4.1"),
            to: version("1.5.0"),
            staged: relative.clone(),
        },
    );
    let report = apply_pending(&dirs).expect("apply");
    assert!(report.committed.is_empty());
    let (tx, problem) = &report.rolled_back[0];
    assert_eq!(tx.state, TxState::RolledBack);
    assert_eq!(problem.code(), "bootstrap.pending.version-mismatch");
    assert_eq!(installed_version(&dirs).as_deref(), Some("1.4.1"));
    assert!(!dirs.root().join(relative).exists());
}

#[test]
fn restores_the_kept_version_when_the_update_cannot_finish() {
    let (_dir, dirs) = setup();
    plugin_at(&dirs.live(&id()), NAME, "1.4.1");
    let op = update(&dirs, "1.4.1", "1.4.2");
    let txid = prepare(&dirs, op);
    Journal::new(dirs.journal())
        .mark(&txid, TxState::Applying)
        .expect("mark");
    // Interrupted after moving the old version aside; the staged copy has since vanished.
    fs::create_dir_all(dirs.rollback()).expect("mkdir");
    fs::rename(dirs.live(&id()), dirs.rollback_of(&id(), &version("1.4.1"))).expect("aside");
    fs::remove_dir_all(dirs.staging().join(format!("{NAME}@1.4.2"))).expect("rm");

    let report = apply_pending(&dirs).expect("apply");
    assert_eq!(
        report.rolled_back[0].1.code(),
        "bootstrap.pending.staged-missing"
    );
    assert_eq!(installed_version(&dirs).as_deref(), Some("1.4.1"));
    assert!(dirs.rollbacks(&id()).is_empty());
}

#[test]
fn refuses_a_staged_path_outside_staging() {
    let (_dir, dirs) = setup();
    plugin_at(&dirs.root().join("elsewhere"), NAME, "1.0.0");
    prepare(
        &dirs,
        PendingOp::Install {
            staged: PathBuf::from("staging/../elsewhere"),
        },
    );
    let report = apply_pending(&dirs).expect("apply");
    assert_eq!(report.rolled_back[0].1.code(), "plugin.staging.outside");
    assert!(dirs.root().join("elsewhere").exists());
    assert!(!dirs.live(&id()).exists());
}

#[test]
fn uninstalls_with_kept_versions() {
    let (_dir, dirs) = setup();
    plugin_at(&dirs.live(&id()), NAME, "1.4.2");
    plugin_at(&dirs.rollback_of(&id(), &version("1.4.1")), NAME, "1.4.1");
    prepare(&dirs, PendingOp::Uninstall);
    let report = apply_pending(&dirs).expect("apply");
    assert_eq!(report.committed.len(), 1);
    assert!(!dirs.live(&id()).exists());
    assert!(dirs.rollbacks(&id()).is_empty());
    assert!(!dirs.trash().exists());
    // Running again finds nothing left to do.
    assert!(apply_pending(&dirs).expect("again").committed.is_empty());
}

#[test]
fn cleans_leftovers_but_keeps_downloads() {
    let (_dir, dirs) = setup();
    let orphan = dirs.staging().join("org.devlive.devforge.old@0.1.0");
    plugin_at(&orphan, "org.devlive.devforge.old", "0.1.0");
    fs::create_dir_all(dirs.staging().join(".tmp-1-0")).expect("temp");
    fs::create_dir_all(dirs.trash().join("x")).expect("trash");
    let download = dirs.staging().join(format!("{NAME}@2.0.0.part"));
    fs::write(&download, b"partial").expect("part");

    let report = apply_pending(&dirs).expect("apply");
    assert_eq!(report.cleaned, 3);
    assert!(!orphan.exists() && !dirs.trash().exists());
    assert!(download.exists());
}

#[test]
fn rolls_back_to_the_kept_version() {
    let (_dir, dirs) = setup();
    plugin_at(&dirs.live(&id()), NAME, "1.4.2");
    plugin_at(&dirs.rollback_of(&id(), &version("1.4.1")), NAME, "1.4.1");
    prepare(
        &dirs,
        PendingOp::Rollback {
            from: version("1.4.2"),
            to: version("1.4.1"),
        },
    );
    let report = apply_pending(&dirs).expect("apply");
    assert_eq!(report.committed.len(), 1, "{:?}", report.rolled_back);
    assert_eq!(installed_version(&dirs).as_deref(), Some("1.4.1"));
    assert_eq!(
        dirs.rollbacks(&id()),
        vec![dirs.rollback_of(&id(), &version("1.4.2"))]
    );
}

#[test]
fn a_failed_rollback_keeps_both_versions() {
    let (_dir, dirs) = setup();
    plugin_at(&dirs.live(&id()), NAME, "1.4.2");
    // The kept directory claims a different version than the journal expects.
    plugin_at(&dirs.rollback_of(&id(), &version("1.4.1")), NAME, "1.3.0");
    prepare(
        &dirs,
        PendingOp::Rollback {
            from: version("1.4.2"),
            to: version("1.4.1"),
        },
    );
    let report = apply_pending(&dirs).expect("apply");
    assert_eq!(
        report.rolled_back[0].1.code(),
        "bootstrap.pending.version-mismatch"
    );
    assert_eq!(installed_version(&dirs).as_deref(), Some("1.4.2"));
    assert!(dirs.rollback_of(&id(), &version("1.4.1")).exists());
}
