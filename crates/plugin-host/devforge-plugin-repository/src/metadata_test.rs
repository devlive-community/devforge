use devforge_plugin_sign::KeyPair;

use super::{Role, RoleKeys, RootMeta, SPEC_VERSION, TimestampMeta, parse, sign, verify_threshold};
use crate::metadata::{MetaRef, SnapshotMeta};

fn key(seed: u8) -> KeyPair {
    KeyPair::from_seed(&[seed; 32])
}

fn root(keys: &[&KeyPair], threshold: u32) -> RootMeta {
    let role = RoleKeys {
        keys: keys.iter().map(|k| k.public().to_hex()).collect(),
        threshold,
    };
    RootMeta {
        spec_version: SPEC_VERSION,
        version: 1,
        expires: 100,
        roles: [Role::Root, Role::Timestamp, Role::Snapshot, Role::Targets]
            .into_iter()
            .map(|r| (r, role.clone()))
            .collect(),
    }
}

fn timestamp() -> TimestampMeta {
    TimestampMeta {
        spec_version: SPEC_VERSION,
        version: 3,
        expires: 100,
        snapshot: MetaRef {
            version: 2,
            length: 10,
            sha256: "00".repeat(32),
        },
    }
}

#[test]
fn signatures_need_the_threshold_of_distinct_role_keys() {
    let (a, b, c) = (key(1), key(2), key(3));
    let root = root(&[&a, &b], 2);
    let both = sign(&timestamp(), &[&a, &b]).expect("sign");
    let (parsed, file) = parse::<TimestampMeta>(&both).expect("parse");
    assert_eq!(parsed, timestamp());
    verify_threshold(&root, Role::Timestamp, &file).expect("two of two");

    // One key twice, or a key outside the role, does not count.
    for signers in [vec![&a, &a], vec![&a, &c]] {
        let bytes = sign(&timestamp(), &signers).expect("sign");
        let (_, file) = parse::<TimestampMeta>(&bytes).expect("parse");
        let error = verify_threshold(&root, Role::Timestamp, &file).expect_err("one");
        assert_eq!(error.code(), "repository.signature.threshold");
    }
}

#[test]
fn signatures_cover_the_content_and_the_role() {
    let a = key(1);
    let root = root(&[&a], 1);
    let bytes = sign(&timestamp(), &[&a]).expect("sign");
    let (_, mut file) = parse::<TimestampMeta>(&bytes).expect("parse");
    // Valid for its own role only.
    let error = verify_threshold(&root, Role::Snapshot, &file).expect_err("role");
    assert_eq!(error.code(), "repository.signature.threshold");
    // Any change to the content breaks it.
    file.signed["version"] = serde_json::json!(4);
    let error = verify_threshold(&root, Role::Timestamp, &file).expect_err("content");
    assert_eq!(error.code(), "repository.signature.threshold");
}

#[test]
fn refuses_malformed_and_unsupported_documents() {
    let a = key(1);
    let error = parse::<SnapshotMeta>(b"{}").expect_err("malformed");
    assert_eq!(error.code(), "repository.metadata.malformed");
    let bytes = sign(&timestamp(), &[&a]).expect("sign");
    // A timestamp is not a snapshot.
    let error = parse::<SnapshotMeta>(&bytes).expect_err("other role");
    assert_eq!(error.code(), "repository.metadata.malformed");
    let mut newer = timestamp();
    newer.spec_version = 2;
    let bytes = sign(&newer, &[&a]).expect("sign");
    let error = parse::<TimestampMeta>(&bytes).expect_err("spec");
    assert_eq!(error.code(), "repository.metadata.unsupported");
}
