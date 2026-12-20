use std::sync::Arc;

use devforge_plugin_repository::{LocalTransport, RepositoryEditor, RepositoryKeys};
use devforge_plugin_sign::KeyPair;
use semver::Version;
use serde_json::json;

use super::UpdateClient;
use crate::release::Channel;

const NOW: u64 = 1_800_000_000_000;
const DAY: u64 = 86_400_000;

fn keys() -> RepositoryKeys {
    RepositoryKeys {
        root: vec![KeyPair::from_seed(&[7; 32])],
        timestamp: KeyPair::from_seed(&[8; 32]),
        snapshot: KeyPair::from_seed(&[9; 32]),
        targets: KeyPair::from_seed(&[10; 32]),
    }
}

fn release(editor: &mut RepositoryEditor, version: &str, channel: &str, bytes: &[u8]) {
    editor
        .add_target(
            &format!("app/linux-x86_64/{version}/DevForge.AppImage"),
            bytes,
            json!({ "release": { "version": version, "channel": channel, "format": "appImage" } }),
        )
        .expect("add");
}

#[test]
fn finds_and_downloads_checked_releases() {
    let dir = tempfile::tempdir().expect("dir");
    let mut editor =
        RepositoryEditor::create(dir.path().to_path_buf(), keys(), NOW, DAY).expect("create");
    release(&mut editor, "1.1.0", "stable", b"one one");
    release(&mut editor, "1.2.0-beta.1", "beta", b"beta");
    editor.publish(NOW).expect("publish");

    let root = std::fs::read(dir.path().join("1.root.json")).expect("root");
    let mut client = UpdateClient::new(
        &root,
        Arc::new(LocalTransport::new(dir.path().to_path_buf())),
        None,
        || NOW + 1,
    )
    .expect("client");
    let current = Version::new(1, 0, 0);
    let found = client
        .check(Channel::Stable, &current, "linux-x86_64")
        .expect("check")
        .expect("release");
    assert_eq!(found.version, Version::new(1, 1, 0));
    assert_eq!(client.download(&found).expect("download"), b"one one");

    // A file changed after signing is refused.
    std::fs::write(dir.path().join("targets").join(&found.path), b"one 0ne").expect("tamper");
    assert_eq!(
        client.download(&found).expect_err("tampered").code(),
        "tuf.hash-mismatch"
    );
    assert_eq!(
        client
            .check(Channel::Beta, &current, "linux-x86_64")
            .expect("check")
            .map(|r| r.version.to_string())
            .as_deref(),
        Some("1.2.0-beta.1")
    );
}
