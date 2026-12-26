//! Repositories in a local directory: read by [`LocalTransport`], written by
//! [`RepositoryEditor`]. The same layout served over HTTP is a remote repository; offline
//! installers and company mirrors can ship it as plain files.
//!
//! ```text
//! <repository>/
//! ├── root.json, 1.root.json, 2.root.json …
//! ├── timestamp.json
//! ├── snapshot.json
//! ├── targets.json
//! └── targets/<plugin id>/<file>.dfp, targets/revocations.json
//! ```

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use devforge_base::{Error, Result};
use devforge_plugin_manifest::Manifest;

use crate::client::Texts;
use devforge_plugin_sign::{
    Fetch, KeyPair, REVOCATIONS, Revocations, RevokedKey, RevokedPlugin, format_utc, key_id,
    key_object, sign_metadata,
};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

const SPEC_VERSION: &str = "1.0.31";

fn io_error(path: &Path, error: &io::Error) -> Error {
    Error::new("repository.io")
        .with("path", path.display().to_string())
        .with("reason", error.to_string())
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// A relative `/`-separated path without empty, `.` or `..` segments.
fn checked(path: &str) -> Result<&str> {
    let valid = !path.is_empty()
        && path.split('/').all(|segment| {
            !segment.is_empty()
                && segment != "."
                && segment != ".."
                && segment
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '@' | '+'))
        });
    if valid {
        Ok(path)
    } else {
        Err(Error::new("repository.path.invalid").with("path", path))
    }
}

/// Reads a repository from a directory.
#[derive(Debug, Clone)]
pub struct LocalTransport {
    root: PathBuf,
}

impl LocalTransport {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }
}

impl Fetch for LocalTransport {
    fn fetch(&self, path: &str, limit: u64) -> Result<Option<Vec<u8>>> {
        let full = self.root.join(checked(path)?);
        let too_large = || {
            Error::new("tuf.too-large")
                .with("path", path)
                .with("limit", limit)
        };
        let meta = match fs::metadata(&full) {
            Ok(meta) => meta,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(io_error(&full, &error)),
        };
        if meta.len() > limit {
            return Err(too_large());
        }
        let bytes = fs::read(&full).map_err(|e| io_error(&full, &e))?;
        if bytes.len() as u64 > limit {
            return Err(too_large());
        }
        Ok(Some(bytes))
    }
}

/// The signing keys of a repository. The root requires all of its keys; the other roles sign
/// with one key each.
#[derive(Debug)]
pub struct RepositoryKeys {
    pub root: Vec<KeyPair>,
    pub timestamp: KeyPair,
    pub snapshot: KeyPair,
    pub targets: KeyPair,
}

impl RepositoryKeys {
    fn root_signed(&self, version: u64, expires: &str) -> Value {
        let mut keys = Map::new();
        let mut ids = |pairs: &[&KeyPair]| -> Vec<String> {
            pairs
                .iter()
                .map(|pair| {
                    let id = key_id(&pair.public());
                    keys.insert(id.clone(), key_object(&pair.public()));
                    id
                })
                .collect()
        };
        let root: Vec<&KeyPair> = self.root.iter().collect();
        let roles = json!({
            "root": { "keyids": ids(&root), "threshold": self.root.len() },
            "timestamp": { "keyids": ids(&[&self.timestamp]), "threshold": 1 },
            "snapshot": { "keyids": ids(&[&self.snapshot]), "threshold": 1 },
            "targets": { "keyids": ids(&[&self.targets]), "threshold": 1 },
        });
        json!({
            "_type": "root", "spec_version": SPEC_VERSION, "version": version,
            "expires": expires, "consistent_snapshot": false, "keys": keys, "roles": roles,
        })
    }
}

/// Publishes packages into a local repository.
#[derive(Debug)]
pub struct RepositoryEditor {
    dir: PathBuf,
    keys: RepositoryKeys,
    /// How long published metadata stays valid, in milliseconds.
    lifetime: u64,
    root_version: u64,
    /// Target path → target entry.
    targets: BTreeMap<String, Value>,
    revocations: Revocations,
    targets_version: u64,
    snapshot_version: u64,
    timestamp_version: u64,
    counter: AtomicU64,
}

impl RepositoryEditor {
    /// Starts a new repository in `dir` (root version 1, nothing published yet). Times are
    /// Unix milliseconds.
    pub fn create(dir: PathBuf, keys: RepositoryKeys, now: u64, lifetime: u64) -> Result<Self> {
        if keys.root.is_empty() {
            return Err(Error::new("repository.keys.missing").with("role", "root"));
        }
        let editor = Self {
            dir,
            keys,
            lifetime,
            root_version: 1,
            targets: BTreeMap::new(),
            revocations: Revocations::default(),
            targets_version: 0,
            snapshot_version: 0,
            timestamp_version: 0,
            counter: AtomicU64::new(0),
        };
        let signed = editor
            .keys
            .root_signed(1, &format_utc(now.saturating_add(lifetime)));
        let signers: Vec<&KeyPair> = editor.keys.root.iter().collect();
        let bytes = sign_metadata(&signed, &signers)?;
        editor.write("1.root.json", &bytes)?;
        editor.write("root.json", &bytes)?;
        Ok(editor)
    }

    /// Opens a repository this editor published before, signing with `keys`.
    pub fn open(dir: PathBuf, keys: RepositoryKeys, lifetime: u64) -> Result<Self> {
        let signed = |name: &str| -> Result<Value> {
            let path = dir.join(name);
            let bytes = fs::read(&path).map_err(|e| io_error(&path, &e))?;
            let file: Value = serde_json::from_slice(&bytes)
                .map_err(|e| Error::new("tuf.malformed").with("reason", e.to_string()))?;
            Ok(file["signed"].clone())
        };
        let version = |value: &Value| value["version"].as_u64().unwrap_or(0);
        let targets_meta = signed("targets.json")?;
        let mut targets: BTreeMap<String, Value> = targets_meta["targets"]
            .as_object()
            .map(|map| map.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
            .unwrap_or_default();
        let revocations = match targets.remove(REVOCATIONS) {
            Some(_) => {
                let path = dir.join("targets").join(REVOCATIONS);
                Revocations::parse(&fs::read(&path).map_err(|e| io_error(&path, &e))?)?
            }
            None => Revocations::default(),
        };
        Ok(Self {
            root_version: version(&signed("root.json")?),
            targets_version: version(&targets_meta),
            snapshot_version: version(&signed("snapshot.json")?),
            timestamp_version: version(&signed("timestamp.json")?),
            dir,
            keys,
            lifetime,
            targets,
            revocations,
            counter: AtomicU64::new(0),
        })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn write(&self, name: &str, bytes: &[u8]) -> Result<()> {
        let path = self.dir.join(checked(name)?);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| io_error(parent, &e))?;
        }
        let temp = self.dir.join(format!(
            ".tmp-{}-{}",
            std::process::id(),
            self.counter.fetch_add(1, Ordering::Relaxed)
        ));
        fs::write(&temp, bytes).map_err(|e| io_error(&temp, &e))?;
        fs::rename(&temp, &path).map_err(|e| io_error(&path, &e))
    }

    fn entry(bytes: &[u8], custom: Option<Value>) -> Value {
        let mut entry = json!({ "length": bytes.len(), "hashes": { "sha256": sha256_hex(bytes) } });
        if let Some(custom) = custom {
            entry["custom"] = custom;
        }
        entry
    }

    /// Adds (or replaces) a package as `targets/<plugin id>/<file name>`. Takes effect at the
    /// next [`publish`](Self::publish). Returns the package path.
    /// `texts` are what the package says of itself, by locale (see [`Texts`]).
    pub fn add_package(
        &mut self,
        file_name: &str,
        bytes: &[u8],
        manifest: Manifest,
        texts: &Texts,
    ) -> Result<String> {
        if file_name.contains('/') {
            return Err(Error::new("repository.path.invalid").with("path", file_name));
        }
        let path = format!("{}/{file_name}", manifest.id());
        self.write(&format!("targets/{}", checked(&path)?), bytes)?;
        let manifest = serde_json::to_value(&manifest)
            .map_err(|e| Error::new("repository.manifest.invalid").with("reason", e.to_string()))?;
        self.targets.insert(
            path.clone(),
            Self::entry(bytes, Some(json!({ "manifest": manifest, "texts": texts }))),
        );
        Ok(path)
    }

    /// Notes `value` as `key` with the package `path` added before, for whoever maintains the
    /// repository; clients leave it alone.
    pub fn describe(&mut self, path: &str, key: &str, value: Value) -> Result<()> {
        let entry = self
            .targets
            .get_mut(path)
            .ok_or_else(|| Error::new("repository.target.unknown").with("path", path))?;
        entry["custom"][key] = value;
        Ok(())
    }

    /// Adds (or replaces) any file as `targets/<path>`, described by `custom`, such as an
    /// application release. Takes effect at the next [`publish`](Self::publish).
    pub fn add_target(&mut self, path: &str, bytes: &[u8], custom: Value) -> Result<()> {
        self.write(&format!("targets/{}", checked(path)?), bytes)?;
        self.targets
            .insert(path.to_string(), Self::entry(bytes, Some(custom)));
        Ok(())
    }

    /// Withdraws a plugin version (`"*"` for all) for `reason`; clients disable it. Takes
    /// effect at the next publish.
    pub fn revoke(&mut self, id: &str, version: &str, reason: &str) {
        match self
            .revocations
            .plugins
            .iter_mut()
            .find(|r| r.id == id && r.reason == reason)
        {
            Some(revoked) if !revoked.versions.iter().any(|v| v == version) => {
                revoked.versions.push(version.to_string());
            }
            Some(_) => {}
            None => self.revocations.plugins.push(RevokedPlugin {
                id: id.to_string(),
                versions: vec![version.to_string()],
                reason: reason.to_string(),
            }),
        }
    }

    /// Makes clients refuse what `key` signed. Takes effect at the next publish.
    pub fn revoke_key(&mut self, key: &str, reason: &str) {
        if !self.revocations.keys.iter().any(|k| k.key == key) {
            self.revocations.keys.push(RevokedKey {
                key: key.to_string(),
                reason: reason.to_string(),
            });
        }
    }

    /// Signs and writes new targets, snapshot and timestamp metadata.
    pub fn publish(&mut self, now: u64) -> Result<()> {
        let expires = format_utc(now.saturating_add(self.lifetime));
        let mut targets = self.targets.clone();
        if self.revocations != Revocations::default() {
            let mut list = serde_json::to_value(&self.revocations).unwrap_or_default();
            list["schema"] = json!(1);
            let bytes = serde_json::to_vec(&list).unwrap_or_default();
            self.write(&format!("targets/{REVOCATIONS}"), &bytes)?;
            targets.insert(REVOCATIONS.to_string(), Self::entry(&bytes, None));
        }
        self.targets_version += 1;
        let targets = sign_metadata(
            &json!({ "_type": "targets", "spec_version": SPEC_VERSION, "version": self.targets_version,
                     "expires": expires, "targets": targets }),
            &[&self.keys.targets],
        )?;
        self.snapshot_version += 1;
        let snapshot = sign_metadata(
            &json!({ "_type": "snapshot", "spec_version": SPEC_VERSION, "version": self.snapshot_version,
                     "expires": expires,
                     "meta": { "targets.json": { "version": self.targets_version,
                                                 "length": targets.len(),
                                                 "hashes": { "sha256": sha256_hex(&targets) } } } }),
            &[&self.keys.snapshot],
        )?;
        // Readers fetch timestamp → snapshot → targets, so write them the other way round.
        self.write("targets.json", &targets)?;
        self.write("snapshot.json", &snapshot)?;
        self.write_timestamp(&snapshot, now)
    }

    fn write_timestamp(&mut self, snapshot: &[u8], now: u64) -> Result<()> {
        self.timestamp_version += 1;
        let timestamp = sign_metadata(
            &json!({ "_type": "timestamp", "spec_version": SPEC_VERSION, "version": self.timestamp_version,
                     "expires": format_utc(now.saturating_add(self.lifetime)),
                     "meta": { "snapshot.json": { "version": self.snapshot_version,
                                                  "length": snapshot.len(),
                                                  "hashes": { "sha256": sha256_hex(snapshot) } } } }),
            &[&self.keys.timestamp],
        )?;
        self.write("timestamp.json", &timestamp)
    }

    /// Re-signs only the timestamp, extending how long clients accept the current state.
    pub fn refresh_timestamp(&mut self, now: u64) -> Result<()> {
        let path = self.dir.join("snapshot.json");
        let snapshot = fs::read(&path).map_err(|e| io_error(&path, &e))?;
        self.write_timestamp(&snapshot, now)
    }

    /// Replaces the keys with `keys` through a new root version signed by the old and the new
    /// root keys, then republishes everything with the new keys.
    pub fn rotate_keys(&mut self, keys: RepositoryKeys, now: u64) -> Result<()> {
        if keys.root.is_empty() {
            return Err(Error::new("repository.keys.missing").with("role", "root"));
        }
        let version = self.root_version + 1;
        let signed = keys.root_signed(version, &format_utc(now.saturating_add(self.lifetime)));
        let signers: Vec<&KeyPair> = self.keys.root.iter().chain(keys.root.iter()).collect();
        let bytes = sign_metadata(&signed, &signers)?;
        self.write(&format!("{version}.root.json"), &bytes)?;
        self.write("root.json", &bytes)?;
        self.root_version = version;
        self.keys = keys;
        self.publish(now)
    }
}

#[cfg(test)]
#[path = "local_test.rs"]
mod tests;
