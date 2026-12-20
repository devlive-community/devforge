use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use devforge_plugin_manifest::Manifest;
use devforge_plugin_sign::KeyPair;
use semver::Version;

use super::RepositoryClient;
use crate::local::{LocalTransport, RepositoryEditor, RepositoryKeys};

const DAY: u64 = 86_400_000;
const NOW: u64 = 1_800_000_000_000;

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

fn texts(name: &str) -> crate::Texts {
    [(
        "en".to_string(),
        [("name".to_string(), name.to_string())].into(),
    )]
    .into()
}

fn repository(dir: &Path) -> RepositoryEditor {
    let mut editor =
        RepositoryEditor::create(dir.to_path_buf(), keys(1), NOW, 7 * DAY).expect("create");
    editor
        .add_package(
            "maven-1.0.0.dfp",
            b"maven one",
            manifest("maven", "1.0.0"),
            &texts("Maven"),
        )
        .expect("add");
    editor
        .add_package(
            "gradle-2.0.0.dfp",
            b"gradle two",
            manifest("gradle", "2.0.0"),
            &texts("Gradle"),
        )
        .expect("add");
    editor.publish(NOW).expect("publish");
    editor
}

/// A client of the repository in `dir`, whose clock `now` sets.
fn client(dir: &Path, now: &Arc<AtomicU64>, cache: Option<&Path>) -> RepositoryClient {
    let root = fs::read(dir.join("1.root.json")).expect("root");
    let now = Arc::clone(now);
    RepositoryClient::new(
        &root,
        Arc::new(LocalTransport::new(dir.to_path_buf())),
        cache.map(Path::to_path_buf),
        move || now.load(Ordering::Relaxed),
    )
    .expect("client")
}

fn paths(client: &RepositoryClient) -> Vec<String> {
    client.offers().into_iter().map(|o| o.path).collect()
}

#[test]
fn lists_and_fetches_verified_packages() {
    let dir = tempfile::tempdir().expect("temp");
    repository(dir.path());
    let now = Arc::new(AtomicU64::new(NOW + 1));
    let mut client = client(dir.path(), &now, None);
    assert!(client.offers().is_empty());
    client.update().expect("update");
    assert_eq!(
        paths(&client),
        [
            "org.devlive.devforge.gradle/gradle-2.0.0.dfp",
            "org.devlive.devforge.maven/maven-1.0.0.dfp"
        ]
    );
    let offer = &client.offers()[1];
    assert_eq!(offer.version(), &Version::new(1, 0, 0));
    assert_eq!(offer.manifest, manifest("maven", "1.0.0"));
    assert!(offer.revoked.is_none());
    assert_eq!(
        offer.text("zh-CN", "name"),
        Some("Maven"),
        "English when untranslated"
    );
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
    assert_eq!(error.code(), "tuf.hash-mismatch");
}

#[test]
fn follows_updates_and_revocations() {
    let dir = tempfile::tempdir().expect("temp");
    let mut editor = repository(dir.path());
    let now = Arc::new(AtomicU64::new(NOW));
    let mut client = client(dir.path(), &now, None);
    client.update().expect("first");

    editor
        .add_package(
            "maven-1.1.0.dfp",
            b"maven 1.1",
            manifest("maven", "1.1.0"),
            &texts("Maven"),
        )
        .expect("add");
    editor.revoke("org.devlive.devforge.maven", "1.0.0", "vulnerability");
    editor.publish(NOW + 10).expect("publish");
    now.store(NOW + 20, Ordering::Relaxed);
    client.update().expect("second");
    assert_eq!(client.offers().len(), 3, "the revocation list is no offer");
    assert_eq!(
        client
            .is_revoked("org.devlive.devforge.maven", &Version::new(1, 0, 0))
            .map(|r| r.reason.as_str()),
        Some("vulnerability")
    );
    let error = client
        .fetch_package("org.devlive.devforge.maven/maven-1.0.0.dfp")
        .expect_err("revoked");
    assert_eq!(error.code(), "repository.target.revoked");

    // Reopening the repository continues its versions and keeps its revocations.
    let mut editor =
        RepositoryEditor::open(dir.path().to_path_buf(), keys(1), 7 * DAY).expect("open");
    editor.revoke_key(
        &KeyPair::from_seed(&[50; 32]).public().to_hex(),
        "key-compromised",
    );
    editor.publish(NOW + 30).expect("publish");
    now.store(NOW + 40, Ordering::Relaxed);
    client.update().expect("third");
    assert!(
        client
            .is_revoked("org.devlive.devforge.maven", &Version::new(1, 0, 0))
            .is_some()
    );
    assert_eq!(client.revocations().keys.len(), 1);
}

#[test]
fn refuses_rollback_and_frozen_metadata() {
    let dir = tempfile::tempdir().expect("temp");
    let cache = tempfile::tempdir().expect("cache");
    let mut editor = repository(dir.path());
    let old = tempfile::tempdir().expect("old");
    for name in ["timestamp.json", "snapshot.json", "targets.json"] {
        fs::copy(dir.path().join(name), old.path().join(name)).expect("copy");
    }
    editor.publish(NOW + 10).expect("publish");
    let now = Arc::new(AtomicU64::new(NOW + 20));
    client(dir.path(), &now, Some(cache.path()))
        .update()
        .expect("v2");

    // The old metadata served again, to a client restarted with what it kept.
    for name in ["timestamp.json", "snapshot.json", "targets.json"] {
        fs::copy(old.path().join(name), dir.path().join(name)).expect("copy");
    }
    let error = client(dir.path(), &now, Some(cache.path()))
        .update()
        .expect_err("rollback");
    assert_eq!(error.code(), "tuf.rollback");

    // A repository nobody re-signs freezes.
    editor.publish(NOW + 30).expect("publish");
    now.store(NOW + 8 * DAY, Ordering::Relaxed);
    let error = client(dir.path(), &now, None).update().expect_err("frozen");
    assert_eq!(error.code(), "tuf.expired");
    editor.refresh_timestamp(NOW + 2 * DAY).expect("refresh");
    now.store(NOW + 3 * DAY, Ordering::Relaxed);
    client(dir.path(), &now, None)
        .update()
        .expect("fresh again");
}

#[test]
fn follows_key_rotation() {
    let dir = tempfile::tempdir().expect("temp");
    let mut editor = repository(dir.path());
    let now = Arc::new(AtomicU64::new(NOW));
    let mut client = client(dir.path(), &now, None);
    client.update().expect("first");
    editor.rotate_keys(keys(20), NOW + 10).expect("rotate");
    now.store(NOW + 20, Ordering::Relaxed);
    client.update().expect("rotated");
    assert_eq!(paths(&client).len(), 2);

    // Metadata signed with the old keys no longer counts.
    let mut stale =
        RepositoryEditor::open(dir.path().to_path_buf(), keys(1), 7 * DAY).expect("open");
    stale.publish(NOW + 30).expect("publish");
    let error = client.update().expect_err("old keys");
    assert_eq!(error.code(), "tuf.signature-threshold");
}
