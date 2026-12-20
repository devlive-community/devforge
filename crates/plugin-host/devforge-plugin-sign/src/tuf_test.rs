use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use devforge_base::Result;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::{Fetch, Repository, format_utc, key_id, key_object, parse_utc, sign_metadata};
use crate::key::{KeyPair, hex};

const FUTURE: &str = "2030-01-01T00:00:00Z";
const PAST: &str = "2020-01-01T00:00:00Z";

/// A repository serving files from memory.
#[derive(Default)]
struct Served {
    files: Mutex<HashMap<String, Vec<u8>>>,
}

impl Served {
    fn put(&self, path: &str, bytes: Vec<u8>) {
        self.files
            .lock()
            .expect("lock")
            .insert(path.to_string(), bytes);
    }

    fn remove(&self, path: &str) {
        self.files.lock().expect("lock").remove(path);
    }
}

impl Fetch for Served {
    fn fetch(&self, path: &str, limit: u64) -> Result<Option<Vec<u8>>> {
        let file = self.files.lock().expect("lock").get(path).cloned();
        if let Some(bytes) = &file
            && bytes.len() as u64 > limit
        {
            return Err(devforge_base::Error::new("tuf.too-large"));
        }
        Ok(file)
    }
}

fn key(seed: u8) -> KeyPair {
    KeyPair::from_seed(&[seed; 32])
}

/// The keys of each role: root 1, timestamp 2, snapshot 3, targets 4.
struct Keys {
    root: Vec<KeyPair>,
    root_threshold: u32,
    timestamp: KeyPair,
    snapshot: KeyPair,
    targets: KeyPair,
}

impl Keys {
    fn new() -> Self {
        Self {
            root: vec![key(1)],
            root_threshold: 1,
            timestamp: key(2),
            snapshot: key(3),
            targets: key(4),
        }
    }
}

fn root_signed(keys: &Keys, version: u64, expires: &str, consistent: bool) -> Value {
    let mut all = serde_json::Map::new();
    let mut ids = |pairs: &[&KeyPair]| -> Vec<String> {
        pairs
            .iter()
            .map(|pair| {
                let id = key_id(&pair.public());
                all.insert(id.clone(), key_object(&pair.public()));
                id
            })
            .collect()
    };
    let root_ids = ids(&keys.root.iter().collect::<Vec<_>>());
    let timestamp = ids(&[&keys.timestamp]);
    let snapshot = ids(&[&keys.snapshot]);
    let targets = ids(&[&keys.targets]);
    json!({
        "_type": "root", "spec_version": "1.0.31", "version": version, "expires": expires,
        "consistent_snapshot": consistent, "keys": all,
        "roles": {
            "root": { "keyids": root_ids, "threshold": keys.root_threshold },
            "timestamp": { "keyids": timestamp, "threshold": 1 },
            "snapshot": { "keyids": snapshot, "threshold": 1 },
            "targets": { "keyids": targets, "threshold": 1 },
        }
    })
}

fn sha(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

fn meta(
    kind: &str,
    version: u64,
    expires: &str,
    file: &str,
    of: u64,
    bytes: Option<&[u8]>,
) -> Value {
    let mut entry = json!({ "version": of });
    if let Some(bytes) = bytes {
        entry["length"] = json!(bytes.len());
        entry["hashes"] = json!({ "sha256": sha(bytes) });
    }
    json!({ "_type": kind, "spec_version": "1.0.31", "version": version, "expires": expires, "meta": { file: entry } })
}

/// Publishes targets, snapshot and timestamp of the given versions (not consistent).
fn publish(served: &Served, keys: &Keys, version: u64, files: &[(&str, &[u8])]) {
    let mut targets = serde_json::Map::new();
    for (path, bytes) in files {
        targets.insert(
            (*path).to_string(),
            json!({ "length": bytes.len(), "hashes": { "sha256": sha(bytes) } }),
        );
        served.put(&format!("targets/{path}"), bytes.to_vec());
    }
    let targets = sign_metadata(
        &json!({ "_type": "targets", "spec_version": "1.0.31", "version": version, "expires": FUTURE, "targets": targets }),
        &[&keys.targets],
    )
    .expect("targets");
    let snapshot = sign_metadata(
        &meta("snapshot", version, FUTURE, "targets.json", version, None),
        &[&keys.snapshot],
    )
    .expect("snapshot");
    let timestamp = sign_metadata(
        &meta(
            "timestamp",
            version,
            FUTURE,
            "snapshot.json",
            version,
            Some(&snapshot),
        ),
        &[&keys.timestamp],
    )
    .expect("timestamp");
    served.put("targets.json", targets);
    served.put("snapshot.json", snapshot);
    served.put("timestamp.json", timestamp);
}

fn now() -> u64 {
    parse_utc("2027-06-01T00:00:00Z").expect("now")
}

fn shipped(keys: &Keys) -> Vec<u8> {
    let refs: Vec<&KeyPair> = keys.root.iter().collect();
    sign_metadata(&root_signed(keys, 1, FUTURE, false), &refs).expect("root")
}

fn open(served: &Arc<Served>, keys: &Keys, cache: Option<std::path::PathBuf>) -> Repository {
    Repository::new(&shipped(keys), served.clone(), cache, now).expect("repository")
}

#[test]
fn published_files_are_fetched_only_as_the_targets_say() {
    let keys = Keys::new();
    let served = Arc::new(Served::default());
    publish(
        &served,
        &keys,
        1,
        &[("plugins/tool-1.0.0.dfp", b"package bytes")],
    );
    let mut repository = open(&served, &keys, None);
    assert!(repository.targets().is_empty(), "nothing before a refresh");
    assert_eq!(
        repository
            .fetch_target("plugins/tool-1.0.0.dfp")
            .expect_err("early")
            .code(),
        "tuf.not-refreshed"
    );
    repository.refresh().expect("refresh");
    assert_eq!(repository.targets().len(), 1);
    assert_eq!(
        repository
            .fetch_target("plugins/tool-1.0.0.dfp")
            .expect("target"),
        b"package bytes"
    );
    served.put("targets/plugins/tool-1.0.0.dfp", b"package bytez".to_vec());
    assert_eq!(
        repository
            .fetch_target("plugins/tool-1.0.0.dfp")
            .expect_err("changed")
            .code(),
        "tuf.hash-mismatch"
    );
    served.put(
        "targets/plugins/tool-1.0.0.dfp",
        b"longer package bytes".to_vec(),
    );
    assert_eq!(
        repository
            .fetch_target("plugins/tool-1.0.0.dfp")
            .expect_err("longer")
            .code(),
        "tuf.too-large"
    );
    assert_eq!(
        repository
            .fetch_target("plugins/other.dfp")
            .expect_err("unknown")
            .code(),
        "tuf.target-unknown"
    );
}

#[test]
fn metadata_must_be_signed_by_the_keys_of_its_role() {
    let keys = Keys::new();
    let served = Arc::new(Served::default());
    publish(&served, &keys, 1, &[]);
    // A timestamp signed by the snapshot key.
    let forged = sign_metadata(
        &meta("timestamp", 1, FUTURE, "snapshot.json", 1, None),
        &[&keys.snapshot],
    )
    .expect("forged");
    served.put("timestamp.json", forged);
    let mut repository = open(&served, &keys, None);
    let error = repository.refresh().expect_err("forged");
    assert_eq!(error.code(), "tuf.signature-threshold");
    assert_eq!(error.params()["role"].to_string(), "\"timestamp\"");

    // A changed body breaks the signature.
    publish(&served, &keys, 1, &[]);
    let mut bytes: Value =
        serde_json::from_slice(&served.files.lock().expect("lock")["targets.json"]).expect("json");
    bytes["signed"]["targets"] = json!({ "evil": { "length": 1, "hashes": { "sha256": "00" } } });
    served.put("targets.json", serde_json::to_vec(&bytes).expect("json"));
    assert_eq!(
        repository.refresh().expect_err("changed").code(),
        "tuf.signature-threshold"
    );
}

#[test]
fn a_threshold_counts_each_key_once() {
    let mut keys = Keys::new();
    keys.root = vec![key(1), key(9)];
    keys.root_threshold = 2;
    let signed = root_signed(&keys, 1, FUTURE, false);
    let twice = sign_metadata(&signed, &[&keys.root[0], &keys.root[0]]).expect("twice");
    let served: Arc<Served> = Arc::default();
    let error = Repository::new(&twice, served.clone(), None, now).expect_err("one key twice");
    assert_eq!(error.code(), "tuf.signature-threshold");
    let both = sign_metadata(&signed, &[&keys.root[0], &keys.root[1]]).expect("both");
    Repository::new(&both, served, None, now).expect("two keys");
}

#[test]
fn roots_rotate_only_when_old_and_new_keys_both_sign() {
    let keys = Keys::new();
    let served = Arc::new(Served::default());
    publish(&served, &keys, 1, &[]);
    let mut rotated = Keys::new();
    rotated.root = vec![key(11)];
    rotated.timestamp = key(12);
    let signed = root_signed(&rotated, 2, FUTURE, false);

    served.put(
        "2.root.json",
        sign_metadata(&signed, &[&rotated.root[0]]).expect("new only"),
    );
    let mut repository = open(&served, &keys, None);
    assert_eq!(
        repository.refresh().expect_err("new only").code(),
        "tuf.signature-threshold"
    );

    let wrong = root_signed(&rotated, 3, FUTURE, false);
    served.put(
        "2.root.json",
        sign_metadata(&wrong, &[&keys.root[0], &rotated.root[0]]).expect("wrong"),
    );
    assert_eq!(
        repository.refresh().expect_err("version").code(),
        "tuf.version-mismatch"
    );

    served.put(
        "2.root.json",
        sign_metadata(&signed, &[&keys.root[0], &rotated.root[0]]).expect("both"),
    );
    // The new timestamp key now signs; the old one no longer counts.
    assert_eq!(
        repository.refresh().expect_err("old ts").code(),
        "tuf.signature-threshold"
    );
    assert_eq!(repository.root_version(), 2);
    publish(&served, &rotated, 1, &[]);
    repository.refresh().expect("refresh");
}

#[test]
fn old_or_expired_metadata_is_refused() {
    let keys = Keys::new();
    let served = Arc::new(Served::default());
    let dir = tempfile::tempdir().expect("dir");
    publish(&served, &keys, 1, &[]);
    let old = served.files.lock().expect("lock").clone();
    publish(&served, &keys, 2, &[]);
    let mut repository = open(&served, &keys, Some(dir.path().to_path_buf()));
    repository.refresh().expect("v2");

    // Serving version 1 again is a rollback, also after a restart (kept metadata).
    for (path, bytes) in &old {
        served.put(path, bytes.clone());
    }
    assert_eq!(
        repository.refresh().expect_err("rollback").code(),
        "tuf.rollback"
    );
    let mut restarted = open(&served, &keys, Some(dir.path().to_path_buf()));
    assert_eq!(
        restarted.refresh().expect_err("rollback").code(),
        "tuf.rollback"
    );

    // A snapshot that is not the one the timestamp names (as long, other bytes).
    publish(&served, &keys, 3, &[]);
    let stale = sign_metadata(
        &meta("snapshot", 4, FUTURE, "targets.json", 3, None),
        &[&keys.snapshot],
    )
    .expect("snapshot");
    served.put("snapshot.json", stale);
    assert_eq!(
        repository.refresh().expect_err("hash").code(),
        "tuf.hash-mismatch"
    );

    // An expired timestamp: the repository is frozen.
    publish(&served, &keys, 4, &[]);
    let frozen = sign_metadata(
        &meta("timestamp", 5, PAST, "snapshot.json", 4, None),
        &[&keys.timestamp],
    )
    .expect("timestamp");
    served.put("timestamp.json", frozen);
    let error = repository.refresh().expect_err("expired");
    assert_eq!(error.code(), "tuf.expired");
    assert_eq!(error.params()["role"].to_string(), "\"timestamp\"");
}

#[test]
fn a_rotated_root_is_kept_and_an_expired_one_stops_everything() {
    let keys = Keys::new();
    let served = Arc::new(Served::default());
    let dir = tempfile::tempdir().expect("dir");
    publish(&served, &keys, 1, &[]);
    let refs: Vec<&KeyPair> = keys.root.iter().collect();
    served.put(
        "2.root.json",
        sign_metadata(&root_signed(&keys, 2, FUTURE, false), &refs).expect("2"),
    );
    open(&served, &keys, Some(dir.path().to_path_buf()))
        .refresh()
        .expect("refresh");
    let restarted = open(&served, &keys, Some(dir.path().to_path_buf()));
    assert_eq!(restarted.root_version(), 2, "kept");

    served.put(
        "3.root.json",
        sign_metadata(&root_signed(&keys, 3, PAST, false), &refs).expect("3"),
    );
    let mut repository = open(&served, &keys, None);
    let error = repository.refresh().expect_err("expired root");
    assert_eq!(error.code(), "tuf.expired");
    assert_eq!(error.params()["role"].to_string(), "\"root\"");
}

#[test]
fn consistent_snapshots_name_files_by_version_and_hash() {
    let keys = Keys::new();
    let served = Arc::new(Served::default());
    let refs: Vec<&KeyPair> = keys.root.iter().collect();
    let root = sign_metadata(&root_signed(&keys, 1, FUTURE, true), &refs).expect("root");
    let package: &[u8] = b"package";
    let targets = sign_metadata(
        &json!({ "_type": "targets", "spec_version": "1.0.0", "version": 7, "expires": FUTURE,
                 "targets": { "plugins/tool.dfp": { "length": package.len(), "hashes": { "sha256": sha(package) } } } }),
        &[&keys.targets],
    )
    .expect("targets");
    let snapshot = sign_metadata(
        &meta("snapshot", 5, FUTURE, "targets.json", 7, Some(&targets)),
        &[&keys.snapshot],
    )
    .expect("snapshot");
    let timestamp = sign_metadata(
        &meta("timestamp", 9, FUTURE, "snapshot.json", 5, None),
        &[&keys.timestamp],
    )
    .expect("timestamp");
    served.put("7.targets.json", targets);
    served.put("5.snapshot.json", snapshot);
    served.put("timestamp.json", timestamp);
    served.put(
        &format!("targets/plugins/{}.tool.dfp", sha(package)),
        package.to_vec(),
    );
    let mut repository = Repository::new(&root, served.clone(), None, now).expect("repository");
    repository.refresh().expect("refresh");
    assert_eq!(
        repository.fetch_target("plugins/tool.dfp").expect("target"),
        package
    );
    served.remove(&format!("targets/plugins/{}.tool.dfp", sha(package)));
    assert_eq!(
        repository
            .fetch_target("plugins/tool.dfp")
            .expect_err("gone")
            .code(),
        "tuf.missing"
    );
}

#[test]
fn a_key_id_must_be_the_hash_of_its_key() {
    let keys = Keys::new();
    let mut signed = root_signed(&keys, 1, FUTURE, false);
    let id = key_id(&keys.root[0].public());
    // The root key listed under the id of another key's object.
    signed["keys"][&id] = key_object(&key(99).public());
    let bytes = sign_metadata(&signed, &[&keys.root[0]]).expect("root");
    let error = Repository::new(&bytes, Arc::new(Served::default()), None, now).expect_err("id");
    assert_eq!(error.code(), "tuf.key-id-mismatch");
}

#[test]
fn times_are_read_in_utc() {
    assert_eq!(parse_utc("1970-01-01T00:00:00Z"), Some(0));
    assert_eq!(parse_utc("2027-06-01T08:30:05Z"), Some(1_811_838_605_000));
    assert_eq!(parse_utc("2027-06-01T08:30:05+01:00"), None);
    assert_eq!(parse_utc("2027-13-01T00:00:00Z"), None);
    for time in [
        "1970-01-01T00:00:00Z",
        "2000-02-29T23:59:59Z",
        "2027-06-01T08:30:05Z",
    ] {
        assert_eq!(format_utc(parse_utc(time).expect("time")), time);
    }
}
