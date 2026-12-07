use std::fs;
use std::path::Path;

use devforge_plugin_manifest::Manifest;
use devforge_plugin_sign::KeyPair;
use semver::Version;

use super::{RepositoryClient, TrustedState};
use crate::local::{LocalTransport, RepositoryEditor, RepositoryKeys};

const DAY: u64 = 86_400;
const NOW: u64 = 1_800_000_000;

fn keys(base: u8) -> RepositoryKeys {
    RepositoryKeys {
        root: vec![
            KeyPair::from_seed(&[base; 32]),
            KeyPair::from_seed(&[base + 1; 32]),
        ],
        timestamp: KeyPair::from_seed(&[base + 2; 32]),
        snapshot: KeyPair::from_seed(&[base + 3; 32]),
        targets: KeyPair::from_seed(&[base + 4; 32]),
    }
}

fn manifest(name: &str, version: &str) -> Manifest {
    Manifest::parse(&format!(
        "schema = 1\n[plugin]\nid = \"org.devlive.devforge.{name}\"\nname = \"plugin.{name}.name\"\nversion = \"{version}\"\n"
    ))
    .expect("manifest")
}

fn repository(dir: &Path) -> RepositoryEditor {
    let mut editor =
        RepositoryEditor::create(dir.to_path_buf(), keys(1), NOW, 7 * DAY).expect("create");
    editor
        .add_package("maven-1.0.0.dfp", b"maven one", manifest("maven", "1.0.0"))
        .expect("add");
    editor
        .add_package(
            "gradle-2.0.0.dfp",
            b"gradle two",
            manifest("gradle", "2.0.0"),
        )
        .expect("add");
    editor.publish(NOW).expect("publish");
    editor
}

fn new_client(dir: &Path) -> RepositoryClient<LocalTransport> {
    let root = fs::read(dir.join("root.json")).expect("root");
    RepositoryClient::new(
        LocalTransport::new(dir.to_path_buf()),
        TrustedState::from_root(&root).expect("trusted root"),
    )
}

fn paths(client: &RepositoryClient<LocalTransport>) -> Vec<String> {
    client.offers().into_iter().map(|o| o.path).collect()
}

#[test]
fn lists_and_fetches_verified_packages() {
    let dir = tempfile::tempdir().expect("temp");
    repository(dir.path());
    let mut client = new_client(dir.path());
    assert!(client.offers().is_empty());
    client.update(NOW + 1).expect("update");
    assert_eq!(
        paths(&client),
        [
            "org.devlive.devforge.gradle/gradle-2.0.0.dfp",
            "org.devlive.devforge.maven/maven-1.0.0.dfp"
        ]
    );
    let offer = &client.offers()[1];
    assert_eq!(offer.version(), &Version::new(1, 0, 0));
    assert!(!offer.revoked);
    assert_eq!(
        client.fetch_package(&offer.path).expect("fetch"),
        b"maven one"
    );
    let error = client
        .fetch_package("org.devlive.devforge.x/x.dfp")
        .expect_err("unknown");
    assert_eq!(error.code(), "repository.target.unknown");

    // A tampered package is refused.
    fs::write(dir.path().join("targets").join(&offer.path), b"maven 0ne").expect("tamper");
    let error = client.fetch_package(&offer.path).expect_err("tampered");
    assert_eq!(error.code(), "repository.digest-mismatch");

    // The trusted state survives a restart.
    let json = serde_json::to_vec(client.state()).expect("save");
    let state: TrustedState = serde_json::from_slice(&json).expect("load");
    assert_eq!(&state, client.state());
}

#[test]
fn follows_updates_and_revocations() {
    let dir = tempfile::tempdir().expect("temp");
    let mut editor = repository(dir.path());
    let mut client = new_client(dir.path());
    client.update(NOW).expect("first");

    editor
        .add_package("maven-1.1.0.dfp", b"maven 1.1", manifest("maven", "1.1.0"))
        .expect("add");
    editor.revoke("org.devlive.devforge.maven", &Version::new(1, 0, 0));
    editor.publish(NOW + 10).expect("publish");
    client.update(NOW + 20).expect("second");
    assert_eq!(client.offers().len(), 3);
    assert!(client.is_revoked("org.devlive.devforge.maven", &Version::new(1, 0, 0)));
    let error = client
        .fetch_package("org.devlive.devforge.maven/maven-1.0.0.dfp")
        .expect_err("revoked");
    assert_eq!(error.code(), "repository.target.revoked");

    // Reopening the repository continues its versions.
    let mut editor =
        RepositoryEditor::open(dir.path().to_path_buf(), keys(1), 7 * DAY).expect("open");
    editor.publish(NOW + 30).expect("publish");
    client.update(NOW + 40).expect("third");
    assert_eq!(client.state().targets.as_ref().map(|t| t.version), Some(3));
}

fn copy(dir: &Path, names: &[&str], to: &Path) {
    for name in names {
        fs::copy(dir.join(name), to.join(name)).expect("copy");
    }
}

#[test]
fn refuses_rollback_freeze_and_mixed_metadata() {
    let dir = tempfile::tempdir().expect("temp");
    let old = tempfile::tempdir().expect("old");
    let mut editor = repository(dir.path());
    copy(
        dir.path(),
        &["timestamp.json", "snapshot.json", "targets.json"],
        old.path(),
    );
    let mut client = new_client(dir.path());
    client.update(NOW).expect("first");
    editor.publish(NOW + 10).expect("publish");
    client.update(NOW + 20).expect("second");

    // Replaying the old metadata is a rollback.
    let new = tempfile::tempdir().expect("new");
    copy(
        dir.path(),
        &["timestamp.json", "snapshot.json", "targets.json"],
        new.path(),
    );
    copy(
        old.path(),
        &["timestamp.json", "snapshot.json", "targets.json"],
        dir.path(),
    );
    let error = client.update(NOW + 30).expect_err("rollback");
    assert_eq!(error.code(), "repository.metadata.rollback");

    // A new timestamp with an old snapshot does not match what the timestamp promises.
    copy(new.path(), &["timestamp.json"], dir.path());
    let mut fresh = new_client(dir.path());
    let error = fresh.update(NOW + 30).expect_err("mixed");
    assert!(
        matches!(
            error.code(),
            "repository.length-mismatch" | "repository.digest-mismatch"
        ),
        "{error:?}"
    );
    copy(new.path(), &["snapshot.json", "targets.json"], dir.path());
    client.update(NOW + 30).expect("restored");
    fresh.update(NOW + 30).expect("fresh restored");

    // Metadata that is not refreshed expires: the repository cannot freeze a client.
    let error = client.update(NOW + 8 * DAY).expect_err("frozen");
    assert_eq!(error.code(), "repository.metadata.expired");
    editor.refresh_timestamp(NOW + 8 * DAY).expect("refresh");
    // Only the timestamp was refreshed; the snapshot and targets have expired too.
    let error = client.update(NOW + 8 * DAY).expect_err("stale");
    assert_eq!(error.code(), "repository.metadata.expired");
}

#[test]
fn rejects_metadata_signed_by_the_wrong_keys() {
    let dir = tempfile::tempdir().expect("temp");
    repository(dir.path());
    // Someone with only their own keys rewrites the repository.
    let forged = tempfile::tempdir().expect("forged");
    let mut other =
        RepositoryEditor::create(forged.path().to_path_buf(), keys(50), NOW, DAY).expect("create");
    other
        .add_package("maven-9.0.0.dfp", b"evil", manifest("maven", "9.0.0"))
        .expect("add");
    other.publish(NOW).expect("publish");
    copy(
        forged.path(),
        &["timestamp.json", "snapshot.json", "targets.json"],
        dir.path(),
    );
    let mut client = new_client(dir.path());
    let error = client.update(NOW).expect_err("forged");
    assert_eq!(error.code(), "repository.signature.threshold");

    // A new root signed only by the forger is not followed.
    fs::copy(
        forged.path().join("1.root.json"),
        dir.path().join("2.root.json"),
    )
    .expect("root");
    let error = client.update(NOW).expect_err("root");
    assert_eq!(error.code(), "repository.signature.threshold");
}

#[test]
fn follows_key_rotation() {
    let dir = tempfile::tempdir().expect("temp");
    let mut editor = repository(dir.path());
    let mut client = new_client(dir.path());
    client.update(NOW).expect("first");
    editor.rotate_keys(keys(20), NOW + 10).expect("rotate");
    client.update(NOW + 20).expect("after rotation");
    assert_eq!(client.state().root.version, 2);
    assert_eq!(paths(&client).len(), 2);
    // A client that only knows root 1 still gets there.
    let mut fresh = RepositoryClient::new(
        LocalTransport::new(dir.path().to_path_buf()),
        TrustedState::from_root(&fs::read(dir.path().join("1.root.json")).expect("root"))
            .expect("trusted"),
    );
    fresh.update(NOW + 20).expect("fresh");
    assert_eq!(fresh.state().root.version, 2);
}
