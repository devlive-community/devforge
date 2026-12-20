use std::sync::Arc;

use devforge_plugin_repository::{LocalTransport, RepositoryKeys};
use devforge_plugin_sign::KeyPair;
use devforge_updater::{Channel, UpdateClient};
use semver::Version;

use super::{Request, init, publish};

fn keys(root: bool) -> RepositoryKeys {
    RepositoryKeys {
        root: if root {
            vec![KeyPair::from_seed(&[1; 32])]
        } else {
            Vec::new()
        },
        timestamp: KeyPair::from_seed(&[2; 32]),
        snapshot: KeyPair::from_seed(&[3; 32]),
        targets: KeyPair::from_seed(&[4; 32]),
    }
}

fn args(text: &str) -> Vec<String> {
    text.split_whitespace().map(str::to_string).collect()
}

#[test]
fn parses_releases_and_refuses_half_of_one() {
    let request = Request::parse(&args(
        "--version v1.2.0 --channel beta --notes en=n.md macos-aarch64=macApp:a.tar.gz --days 7",
    ))
    .expect("parse");
    assert_eq!(request.version, Some(Version::new(1, 2, 0)));
    assert_eq!(request.artifacts.len(), 1);
    assert_eq!(request.days, 7);
    assert_eq!(Request::parse(&[]).expect("refresh only").days, 30);
    assert!(Request::parse(&args("--version 1.0.0 --channel stable")).is_err());
    assert!(
        Request::parse(&args(
            "--version 1.0.0 --channel weekly linux-x86_64=appImage:x"
        ))
        .is_err()
    );
    assert!(
        Request::parse(&args(
            "--version 1.0.0 --channel stable plan9-x86_64=appImage:x"
        ))
        .is_err()
    );
    assert!(Request::parse(&args("--version 1.0.0 --channel stable linux-x86_64=deb:x")).is_err());
    assert!(Request::parse(&args("--days 0")).is_err());
}

#[test]
fn publishes_releases_the_updater_reads() {
    let dir = tempfile::tempdir().expect("dir");
    let repo = dir.path().join("repo");
    let now = 1_800_000_000_000;
    init(&repo, keys(true), now).expect("init");
    assert!(init(&repo, keys(true), now).is_err(), "not twice");

    let image = dir.path().join("DevForge.AppImage");
    std::fs::write(&image, b"image").expect("image");
    let notes = dir.path().join("notes.md");
    std::fs::write(&notes, "Faster start\n").expect("notes");
    let request = Request::parse(&args(&format!(
        "--version 1.1.0 --channel stable --notes en={} linux-x86_64=appImage:{}",
        notes.display(),
        image.display()
    )))
    .expect("parse");
    // The root key is not needed to publish.
    publish(&repo, keys(false), &request, now + 1).expect("publish");

    let root = std::fs::read(repo.join("1.root.json")).expect("root");
    let mut client = UpdateClient::new(
        &root,
        Arc::new(LocalTransport::new(repo.clone())),
        None,
        move || now + 2,
    )
    .expect("client");
    let release = client
        .check(Channel::Stable, &Version::new(1, 0, 0), "linux-x86_64")
        .expect("check")
        .expect("release");
    assert_eq!(release.version, Version::new(1, 1, 0));
    assert_eq!(release.notes_in("en"), Some("Faster start"));
    assert_eq!(client.download(&release).expect("download"), b"image");

    // Signing again keeps what was released.
    publish(
        &repo,
        keys(false),
        &Request::parse(&[]).expect("parse"),
        now + 3,
    )
    .expect("refresh");
    let mut client = UpdateClient::new(
        &root,
        Arc::new(LocalTransport::new(repo)),
        None,
        move || now + 4,
    )
    .expect("client");
    assert!(
        client
            .check(Channel::Stable, &Version::new(1, 0, 0), "linux-x86_64")
            .expect("check")
            .is_some()
    );
}
