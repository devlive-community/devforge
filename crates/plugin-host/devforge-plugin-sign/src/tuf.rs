//! A client of a plugin repository published with The Update Framework (TUF 1.0): the
//! repository's metadata is trusted only as far as the keys of a root the IDE ships with, and
//! the roots that root signed after it, vouch for it.
//!
//! [`Repository::refresh`] follows the specification's client workflow:
//!
//! 1. **root**: `N+1.root.json` while there is one, each signed by a threshold of the trusted
//!    root's keys and of its own, its version one more; the last one must not have expired.
//!    When it rotates the timestamp or snapshot keys, what they signed is forgotten.
//! 2. **timestamp** (`timestamp.json`): signed by the root's timestamp keys, not older than
//!    the one trusted (rollback), naming a snapshot not older, unexpired (freeze).
//! 3. **snapshot** (`snapshot.json`, `<v>.snapshot.json` with consistent snapshots): length
//!    and hashes as the timestamp says, the version it names, no targets version going back.
//! 4. **targets** (`targets.json` or `<v>.targets.json`): as the snapshot says.
//!
//! A target is then fetched (`<dir>/<sha256>.<name>` with consistent snapshots) and kept only
//! when its length and SHA-256 are those the targets metadata gives, so files from different
//! moments of the repository can never be mixed.
//!
//! Only Ed25519 keys (`keytype` and `scheme` `ed25519`, public key hex) are supported; key ids
//! must be the SHA-256 of the key's canonical JSON. Delegated targets are not followed.
//! Errors are `tuf.*` codes with the `role` (or `path`) concerned.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

use devforge_base::{Error, Result};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::canonical::canonical;
use crate::key::{KeyPair, PublicKey, hex, unhex};
use crate::revocation::{REVOCATIONS, Revocations};

/// The most bytes read of a root, a timestamp, and a snapshot or targets whose length the
/// metadata does not give.
const ROOT_LIMIT: u64 = 512 * 1024;
const TIMESTAMP_LIMIT: u64 = 16 * 1024;
const DEFAULT_LIMIT: u64 = 8 * 1024 * 1024;
/// The most root versions taken in one refresh.
const MAX_ROTATIONS: u64 = 32;

/// Reads files of the repository by path relative to its metadata or targets base.
pub trait Fetch: Send + Sync {
    /// The file's bytes, at most `limit` of them (`tuf.too-large` past it); `None` when the
    /// repository has no such file.
    fn fetch(&self, path: &str, limit: u64) -> Result<Option<Vec<u8>>>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    Root,
    Timestamp,
    Snapshot,
    Targets,
}

impl Role {
    fn name(self) -> &'static str {
        match self {
            Self::Root => "root",
            Self::Timestamp => "timestamp",
            Self::Snapshot => "snapshot",
            Self::Targets => "targets",
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
struct Envelope {
    signed: Value,
    signatures: Vec<SignatureEntry>,
}

#[derive(Debug, Clone, Deserialize)]
struct SignatureEntry {
    keyid: String,
    sig: String,
}

#[derive(Debug, Clone, Deserialize)]
struct KeyEntry {
    keytype: String,
    scheme: String,
    keyval: KeyValue,
}

#[derive(Debug, Clone, Deserialize)]
struct KeyValue {
    public: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct RoleKeys {
    keyids: BTreeSet<String>,
    threshold: u32,
}

#[derive(Debug, Clone, Deserialize)]
struct Common {
    #[serde(rename = "_type")]
    kind: String,
    spec_version: String,
    version: u64,
    expires: String,
}

#[derive(Debug, Clone, Deserialize)]
struct Root {
    #[serde(flatten)]
    common: Common,
    #[serde(default)]
    consistent_snapshot: bool,
    keys: BTreeMap<String, Value>,
    roles: BTreeMap<String, RoleKeys>,
}

/// What a timestamp or snapshot says of the file it names.
#[derive(Debug, Clone, Deserialize)]
struct MetaFile {
    version: u64,
    #[serde(default)]
    length: Option<u64>,
    #[serde(default)]
    hashes: Option<BTreeMap<String, String>>,
}

#[derive(Debug, Clone, Deserialize)]
struct Meta {
    #[serde(flatten)]
    common: Common,
    meta: BTreeMap<String, MetaFile>,
}

/// A file the repository publishes.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Target {
    pub length: u64,
    pub hashes: BTreeMap<String, String>,
    /// What the repository says of it besides (a plugin's id and version, …).
    #[serde(default)]
    pub custom: Option<Value>,
}

#[derive(Debug, Clone, Deserialize)]
struct Targets {
    #[serde(flatten)]
    common: Common,
    targets: BTreeMap<String, Target>,
}

/// Metadata checked.
#[derive(Debug, Clone)]
struct Trusted<T> {
    value: T,
}

type Clock = Box<dyn Fn() -> u64 + Send + Sync>;

/// A TUF repository, as far as it has been checked.
pub struct Repository {
    fetch: Arc<dyn Fetch>,
    cache: Option<PathBuf>,
    clock: Clock,
    root: Trusted<Root>,
    timestamp: Option<Trusted<Meta>>,
    snapshot: Option<Trusted<Meta>>,
    targets: Option<Trusted<Targets>>,
}

impl std::fmt::Debug for Repository {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Repository")
            .field("root", &self.root.value.common.version)
            .field("cache", &self.cache)
            .finish_non_exhaustive()
    }
}

fn malformed(role: Role, reason: impl std::fmt::Display) -> Error {
    Error::new("tuf.malformed")
        .with("role", role.name())
        .with("reason", reason.to_string())
}

fn parse<T: DeserializeOwned>(role: Role, value: &Value) -> Result<T> {
    serde_json::from_value(value.clone()).map_err(|e| malformed(role, e))
}

/// The envelope of `bytes`, and its `signed` as `T` after checking its type and spec version.
fn open<T: DeserializeOwned>(role: Role, bytes: &[u8]) -> Result<(Envelope, T)> {
    let envelope: Envelope = serde_json::from_slice(bytes).map_err(|e| malformed(role, e))?;
    let common: Common = parse(role, &envelope.signed)?;
    if common.kind != role.name() {
        return Err(malformed(role, format!("type {}", common.kind)));
    }
    if common.spec_version.split('.').next() != Some("1") {
        return Err(Error::new("tuf.unsupported-spec")
            .with("role", role.name())
            .with("version", common.spec_version));
    }
    let value = parse(role, &envelope.signed)?;
    Ok((envelope, value))
}

/// The canonical JSON of an Ed25519 key, as TUF names it.
pub fn key_object(key: &PublicKey) -> Value {
    json!({ "keytype": "ed25519", "scheme": "ed25519", "keyval": { "public": key.to_hex() } })
}

/// The TUF id of `key`: the SHA-256 of its canonical JSON.
pub fn key_id(key: &PublicKey) -> String {
    let bytes = canonical(&key_object(key)).unwrap_or_default();
    hex(&Sha256::digest(bytes))
}

/// `signed` wrapped with the signatures of `keys`, as a repository publishes it.
pub fn sign_metadata(signed: &Value, keys: &[&KeyPair]) -> Result<Vec<u8>> {
    let message = canonical(signed)?;
    let signatures: Vec<Value> = keys
        .iter()
        .map(|key| json!({ "keyid": key_id(&key.public()), "sig": hex(&key.sign(&message)) }))
        .collect();
    serde_json::to_vec(&json!({ "signed": signed, "signatures": signatures }))
        .map_err(|e| Error::new("tuf.malformed").with("reason", e.to_string()))
}

impl Root {
    /// The keys of `role` that signed `envelope`, at least its threshold of them; else
    /// `tuf.signature-threshold`.
    fn check_signed(&self, role: Role, envelope: &Envelope, checked: Role) -> Result<()> {
        let keys = self
            .roles
            .get(role.name())
            .ok_or_else(|| malformed(Role::Root, format!("no {} role", role.name())))?;
        if keys.threshold == 0 {
            return Err(malformed(Role::Root, "threshold 0"));
        }
        let message = canonical(&envelope.signed)?;
        let mut good = BTreeSet::new();
        for signature in &envelope.signatures {
            if !keys.keyids.contains(&signature.keyid) || good.contains(&signature.keyid) {
                continue;
            }
            let Some(key) = self.key(&signature.keyid)? else {
                continue;
            };
            let Some(sig) = unhex::<64>(&signature.sig) else {
                continue;
            };
            if key.verify(&message, &sig) {
                good.insert(signature.keyid.clone());
            }
        }
        if good.len() < keys.threshold as usize {
            return Err(Error::new("tuf.signature-threshold")
                .with("role", checked.name())
                .with("signed", good.len())
                .with("threshold", keys.threshold));
        }
        Ok(())
    }

    /// The key of `keyid`; `tuf.key-id-mismatch` when the id is not the key's own.
    fn key(&self, keyid: &str) -> Result<Option<PublicKey>> {
        let Some(value) = self.keys.get(keyid) else {
            return Ok(None);
        };
        let Ok(entry) = serde_json::from_value::<KeyEntry>(value.clone()) else {
            return Ok(None);
        };
        if entry.keytype != "ed25519" || entry.scheme != "ed25519" {
            return Ok(None);
        }
        let Ok(key) = PublicKey::from_hex(&entry.keyval.public) else {
            return Ok(None);
        };
        if hex(&Sha256::digest(canonical(value)?)) != keyid {
            return Err(Error::new("tuf.key-id-mismatch").with("key", keyid));
        }
        Ok(Some(key))
    }

    fn role_keys(&self, role: Role) -> Option<&RoleKeys> {
        self.roles.get(role.name())
    }
}

/// Unix milliseconds as `YYYY-MM-DDTHH:MM:SSZ` (seconds truncated), the form TUF dates take.
pub fn format_utc(ms: u64) -> String {
    let seconds = i64::try_from(ms / 1000).unwrap_or(i64::MAX);
    let (days, rest) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    // Civil date from days (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// `YYYY-MM-DDTHH:MM:SSZ` as Unix milliseconds.
pub fn parse_utc(text: &str) -> Option<u64> {
    let b = text.as_bytes();
    if b.len() != 20 || b[4] != b'-' || b[7] != b'-' || b[10] != b'T' || b[13] != b':' {
        return None;
    }
    if b[16] != b':' || b[19] != b'Z' {
        return None;
    }
    let number = |from: usize, to: usize| text.get(from..to)?.parse::<i64>().ok();
    let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    let (hour, minute, second) = (number(11, 13)?, number(14, 16)?, number(17, 19)?);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 {
        return None;
    }
    if second > 60 {
        return None;
    }
    // Days from the civil date (Howard Hinnant's algorithm).
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let seconds = days * 86_400 + hour * 3600 + minute * 60 + second;
    u64::try_from(seconds).ok()?.checked_mul(1000)
}

fn check_fresh(role: Role, common: &Common, now: u64) -> Result<()> {
    let expires = parse_utc(&common.expires).ok_or_else(|| malformed(role, "expires"))?;
    if expires <= now {
        return Err(Error::new("tuf.expired")
            .with("role", role.name())
            .with("expires", common.expires.clone()));
    }
    Ok(())
}

/// `tuf.length-mismatch` / `tuf.hash-mismatch` unless `bytes` are what `length` and `hashes`
/// say (as far as they say; a SHA-256 hash is required when hashes are given).
fn check_file(
    path: &str,
    bytes: &[u8],
    length: Option<u64>,
    hashes: Option<&BTreeMap<String, String>>,
) -> Result<()> {
    if let Some(length) = length
        && bytes.len() as u64 != length
    {
        return Err(Error::new("tuf.length-mismatch")
            .with("path", path)
            .with("expected", length)
            .with("actual", bytes.len() as u64));
    }
    if let Some(hashes) = hashes {
        let expected = hashes
            .get("sha256")
            .ok_or_else(|| Error::new("tuf.hash-unsupported").with("path", path))?;
        if hex(&Sha256::digest(bytes)) != expected.to_ascii_lowercase() {
            return Err(Error::new("tuf.hash-mismatch").with("path", path));
        }
    }
    Ok(())
}

fn version_mismatch(role: Role, expected: u64, actual: u64) -> Error {
    Error::new("tuf.version-mismatch")
        .with("role", role.name())
        .with("expected", expected)
        .with("actual", actual)
}

fn rollback(role: Role, trusted: u64, offered: u64) -> Error {
    Error::new("tuf.rollback")
        .with("role", role.name())
        .with("trusted", trusted)
        .with("offered", offered)
}

impl Repository {
    /// A repository trusting `root` (the bytes of a root the IDE ships with), or the newer
    /// root kept in `cache` from an earlier refresh. `now` gives Unix milliseconds.
    pub fn new(
        root: &[u8],
        fetch: Arc<dyn Fetch>,
        cache: Option<PathBuf>,
        now: impl Fn() -> u64 + Send + Sync + 'static,
    ) -> Result<Self> {
        let shipped = Self::self_signed_root(root)?;
        let mut repository = Self {
            fetch,
            cache,
            clock: Box::new(now),
            root: shipped,
            timestamp: None,
            snapshot: None,
            targets: None,
        };
        // What an earlier refresh checked; anything that no longer checks is ignored.
        if let Some(kept) = repository.read_cache("root.json")
            && let Ok(kept) = Self::self_signed_root(&kept)
            && kept.value.common.version > repository.root.value.common.version
        {
            repository.root = kept;
        }
        repository.timestamp = repository.cached_meta(Role::Timestamp);
        repository.snapshot = repository.cached_meta(Role::Snapshot);
        if let Some(bytes) = repository.read_cache("targets.json")
            && let Ok((envelope, value)) = open::<Targets>(Role::Targets, &bytes)
            && repository
                .root
                .value
                .check_signed(Role::Targets, &envelope, Role::Targets)
                .is_ok()
        {
            repository.targets = Some(Trusted { value });
        }
        Ok(repository)
    }

    fn self_signed_root(bytes: &[u8]) -> Result<Trusted<Root>> {
        let (envelope, root) = open::<Root>(Role::Root, bytes)?;
        root.check_signed(Role::Root, &envelope, Role::Root)?;
        Ok(Trusted { value: root })
    }

    fn cached_meta(&self, role: Role) -> Option<Trusted<Meta>> {
        let bytes = self.read_cache(&format!("{}.json", role.name()))?;
        let (envelope, value) = open::<Meta>(role, &bytes).ok()?;
        self.root.value.check_signed(role, &envelope, role).ok()?;
        Some(Trusted { value })
    }

    fn read_cache(&self, name: &str) -> Option<Vec<u8>> {
        std::fs::read(self.cache.as_ref()?.join(name)).ok()
    }

    fn write_cache(&self, name: &str, bytes: &[u8]) {
        let Some(dir) = &self.cache else {
            return;
        };
        let written = std::fs::create_dir_all(dir).and_then(|()| {
            let partial = dir.join(format!("{name}.part"));
            std::fs::write(&partial, bytes)?;
            std::fs::rename(&partial, dir.join(name))
        });
        // Keeping metadata saves fetching it again; failing to is not an error.
        if let Err(error) = written {
            tracing::warn!(%error, name, "TUF metadata was not kept");
        }
    }

    fn forget_cache(&self, name: &str) {
        if let Some(dir) = &self.cache {
            let _ = std::fs::remove_file(dir.join(name));
        }
    }

    fn get(&self, role: Role, path: &str, limit: u64) -> Result<Vec<u8>> {
        self.fetch.fetch(path, limit)?.ok_or_else(|| {
            Error::new("tuf.missing")
                .with("role", role.name())
                .with("path", path)
        })
    }

    /// The version of the root trusted now.
    pub fn root_version(&self) -> u64 {
        self.root.value.common.version
    }

    /// Brings the metadata up to date (see the module documentation).
    pub fn refresh(&mut self) -> Result<()> {
        let now = (self.clock)();
        self.update_root(now)?;
        self.update_timestamp(now)?;
        self.update_snapshot(now)?;
        self.update_targets(now)
    }

    fn update_root(&mut self, now: u64) -> Result<()> {
        for _ in 0..MAX_ROTATIONS {
            let next = self.root.value.common.version + 1;
            let Some(bytes) = self.fetch.fetch(&format!("{next}.root.json"), ROOT_LIMIT)? else {
                break;
            };
            let (envelope, root) = open::<Root>(Role::Root, &bytes)?;
            self.root
                .value
                .check_signed(Role::Root, &envelope, Role::Root)?;
            root.check_signed(Role::Root, &envelope, Role::Root)?;
            if root.common.version != next {
                return Err(version_mismatch(Role::Root, next, root.common.version));
            }
            // New timestamp or snapshot keys make what the old ones signed worthless as a floor
            // (the old keys may have signed versions far ahead to freeze the client).
            if [Role::Timestamp, Role::Snapshot]
                .iter()
                .any(|role| root.role_keys(*role) != self.root.value.role_keys(*role))
            {
                self.timestamp = None;
                self.snapshot = None;
                self.forget_cache("timestamp.json");
                self.forget_cache("snapshot.json");
            }
            self.write_cache("root.json", &bytes);
            self.root = Trusted { value: root };
        }
        check_fresh(Role::Root, &self.root.value.common, now)
    }

    fn update_timestamp(&mut self, now: u64) -> Result<()> {
        let bytes = self.get(Role::Timestamp, "timestamp.json", TIMESTAMP_LIMIT)?;
        let (envelope, timestamp) = open::<Meta>(Role::Timestamp, &bytes)?;
        self.root
            .value
            .check_signed(Role::Timestamp, &envelope, Role::Timestamp)?;
        let snapshot_of = |meta: &Meta| meta.meta.get("snapshot.json").map(|m| m.version);
        let offered = snapshot_of(&timestamp)
            .ok_or_else(|| malformed(Role::Timestamp, "no snapshot.json"))?;
        if let Some(trusted) = &self.timestamp {
            let (old, new) = (trusted.value.common.version, timestamp.common.version);
            if new < old {
                return Err(rollback(Role::Timestamp, old, new));
            }
            if let Some(floor) = snapshot_of(&trusted.value)
                && offered < floor
            {
                return Err(rollback(Role::Snapshot, floor, offered));
            }
        }
        check_fresh(Role::Timestamp, &timestamp.common, now)?;
        self.write_cache("timestamp.json", &bytes);
        self.timestamp = Some(Trusted { value: timestamp });
        Ok(())
    }

    fn consistent(&self) -> bool {
        self.root.value.consistent_snapshot
    }

    fn update_snapshot(&mut self, now: u64) -> Result<()> {
        let meta = self
            .timestamp
            .as_ref()
            .and_then(|t| t.value.meta.get("snapshot.json"))
            .cloned()
            .ok_or_else(|| malformed(Role::Timestamp, "no snapshot.json"))?;
        let path = if self.consistent() {
            format!("{}.snapshot.json", meta.version)
        } else {
            "snapshot.json".to_string()
        };
        let bytes = self.get(Role::Snapshot, &path, meta.length.unwrap_or(DEFAULT_LIMIT))?;
        check_file(&path, &bytes, meta.length, meta.hashes.as_ref())?;
        let (envelope, snapshot) = open::<Meta>(Role::Snapshot, &bytes)?;
        self.root
            .value
            .check_signed(Role::Snapshot, &envelope, Role::Snapshot)?;
        if snapshot.common.version != meta.version {
            return Err(version_mismatch(
                Role::Snapshot,
                meta.version,
                snapshot.common.version,
            ));
        }
        if let Some(trusted) = &self.snapshot {
            for (name, old) in &trusted.value.meta {
                match snapshot.meta.get(name) {
                    Some(new) if new.version >= old.version => {}
                    Some(new) => return Err(rollback(Role::Targets, old.version, new.version)),
                    None => return Err(malformed(Role::Snapshot, format!("{name} removed"))),
                }
            }
        }
        check_fresh(Role::Snapshot, &snapshot.common, now)?;
        self.write_cache("snapshot.json", &bytes);
        self.snapshot = Some(Trusted { value: snapshot });
        Ok(())
    }

    fn update_targets(&mut self, now: u64) -> Result<()> {
        let meta = self
            .snapshot
            .as_ref()
            .and_then(|s| s.value.meta.get("targets.json"))
            .cloned()
            .ok_or_else(|| malformed(Role::Snapshot, "no targets.json"))?;
        let path = if self.consistent() {
            format!("{}.targets.json", meta.version)
        } else {
            "targets.json".to_string()
        };
        let bytes = self.get(Role::Targets, &path, meta.length.unwrap_or(DEFAULT_LIMIT))?;
        check_file(&path, &bytes, meta.length, meta.hashes.as_ref())?;
        let (envelope, targets) = open::<Targets>(Role::Targets, &bytes)?;
        self.root
            .value
            .check_signed(Role::Targets, &envelope, Role::Targets)?;
        if targets.common.version != meta.version {
            return Err(version_mismatch(
                Role::Targets,
                meta.version,
                targets.common.version,
            ));
        }
        check_fresh(Role::Targets, &targets.common, now)?;
        self.write_cache("targets.json", &bytes);
        self.targets = Some(Trusted { value: targets });
        Ok(())
    }

    /// The files the repository publishes, as of the last refresh (none before one).
    pub fn targets(&self) -> BTreeMap<String, Target> {
        self.targets
            .as_ref()
            .map(|t| t.value.targets.clone())
            .unwrap_or_default()
    }

    /// The file `path` of the repository, checked against the targets metadata:
    /// `tuf.target-unknown` when it publishes no such file, `tuf.expired` when the targets
    /// metadata has expired since the last refresh.
    pub fn fetch_target(&self, path: &str) -> Result<Vec<u8>> {
        let target = self.target(path)?;
        let served = if self.consistent() {
            let hash = target
                .hashes
                .get("sha256")
                .ok_or_else(|| Error::new("tuf.hash-unsupported").with("path", path))?;
            match path.rsplit_once('/') {
                Some((dir, name)) => format!("{dir}/{hash}.{name}"),
                None => format!("{hash}.{path}"),
            }
        } else {
            path.to_string()
        };
        let bytes = self
            .fetch
            .fetch(&format!("targets/{served}"), target.length)?
            .ok_or_else(|| Error::new("tuf.missing").with("path", path))?;
        check_file(path, &bytes, Some(target.length), Some(&target.hashes))?;
        Ok(bytes)
    }

    /// Whether `bytes`, had some other way, are the file `path` of the repository; the errors of
    /// [`fetch_target`](Self::fetch_target).
    pub fn check_target(&self, path: &str, bytes: &[u8]) -> Result<()> {
        let target = self.target(path)?;
        check_file(path, bytes, Some(target.length), Some(&target.hashes))
    }

    /// What the targets metadata, still fresh, says of the file `path`.
    fn target(&self, path: &str) -> Result<&Target> {
        let targets = self
            .targets
            .as_ref()
            .ok_or_else(|| Error::new("tuf.not-refreshed"))?;
        check_fresh(Role::Targets, &targets.value.common, (self.clock)())?;
        targets
            .value
            .targets
            .get(path)
            .ok_or_else(|| Error::new("tuf.target-unknown").with("path", path))
    }

    /// What the repository revokes ([`REVOCATIONS`]); none when it publishes no list.
    pub fn revocations(&self) -> Result<Revocations> {
        if !self.targets().contains_key(REVOCATIONS) {
            return Ok(Revocations::default());
        }
        Revocations::parse(&self.fetch_target(REVOCATIONS)?)
    }
}

#[cfg(test)]
#[path = "tuf_test.rs"]
mod tests;
