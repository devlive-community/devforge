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
//! └── targets/<plugin id>/<file>.dfp
//! ```

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use devforge_base::{Error, Result};
use devforge_plugin_manifest::Manifest;
use devforge_plugin_sign::KeyPair;

use crate::client::{Transport, check_length};
use crate::metadata::{
    MetaRef, Role, RoleKeys, RootMeta, SPEC_VERSION, SnapshotMeta, Target, TargetsMeta,
    TimestampMeta, parse, sha256_hex, sign,
};

fn io_error(path: &Path, error: &io::Error) -> Error {
    Error::new("repository.io")
        .with("path", path.display().to_string())
        .with("reason", error.to_string())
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

impl Transport for LocalTransport {
    fn fetch(&self, path: &str, max_length: u64) -> Result<Option<Vec<u8>>> {
        let full = self.root.join(checked(path)?);
        let meta = match fs::metadata(&full) {
            Ok(meta) => meta,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(io_error(&full, &error)),
        };
        check_length(path, meta.len(), max_length)?;
        let bytes = fs::read(&full).map_err(|e| io_error(&full, &e))?;
        check_length(path, bytes.len() as u64, max_length)?;
        Ok(Some(bytes))
    }
}

/// The signing keys of a repository. Each role here signs with every key it is given and
/// requires all of them.
#[derive(Debug)]
pub struct RepositoryKeys {
    pub root: Vec<KeyPair>,
    pub timestamp: KeyPair,
    pub snapshot: KeyPair,
    pub targets: KeyPair,
}

impl RepositoryKeys {
    fn roles(&self) -> std::collections::BTreeMap<Role, RoleKeys> {
        let single = |key: &KeyPair| RoleKeys {
            keys: [key.public().to_hex()].into(),
            threshold: 1,
        };
        [
            (
                Role::Root,
                RoleKeys {
                    keys: self.root.iter().map(|k| k.public().to_hex()).collect(),
                    threshold: u32::try_from(self.root.len()).unwrap_or(u32::MAX),
                },
            ),
            (Role::Timestamp, single(&self.timestamp)),
            (Role::Snapshot, single(&self.snapshot)),
            (Role::Targets, single(&self.targets)),
        ]
        .into()
    }
}

/// Publishes packages into a local repository.
#[derive(Debug)]
pub struct RepositoryEditor {
    dir: PathBuf,
    keys: RepositoryKeys,
    /// How long published metadata stays valid, in seconds.
    lifetime: u64,
    root: RootMeta,
    targets: TargetsMeta,
    snapshot_version: u64,
    timestamp_version: u64,
    counter: AtomicU64,
}

impl RepositoryEditor {
    /// Starts a new repository in `dir` with version 1 of its root.
    pub fn create(dir: PathBuf, keys: RepositoryKeys, now: u64, lifetime: u64) -> Result<Self> {
        if keys.root.is_empty() {
            return Err(Error::new("repository.keys.missing").with("role", "root"));
        }
        let root = RootMeta {
            spec_version: SPEC_VERSION,
            version: 1,
            expires: now + lifetime,
            roles: keys.roles(),
        };
        let editor = Self {
            dir,
            keys,
            lifetime,
            root,
            targets: TargetsMeta {
                spec_version: SPEC_VERSION,
                version: 0,
                expires: 0,
                targets: Default::default(),
                revoked: Default::default(),
            },
            snapshot_version: 0,
            timestamp_version: 0,
            counter: AtomicU64::new(0),
        };
        let signers: Vec<&KeyPair> = editor.keys.root.iter().collect();
        let bytes = sign(&editor.root, &signers)?;
        editor.write("1.root.json", &bytes)?;
        editor.write("root.json", &bytes)?;
        Ok(editor)
    }

    /// Opens a repository this editor published before, signing with `keys`.
    pub fn open(dir: PathBuf, keys: RepositoryKeys, lifetime: u64) -> Result<Self> {
        let read = |name: &str| {
            let path = dir.join(name);
            fs::read(&path).map_err(|e| io_error(&path, &e))
        };
        let (root, _) = parse::<RootMeta>(&read("root.json")?)?;
        let (targets, _) = parse::<TargetsMeta>(&read("targets.json")?)?;
        let (snapshot, _) = parse::<SnapshotMeta>(&read("snapshot.json")?)?;
        let (timestamp, _) = parse::<TimestampMeta>(&read("timestamp.json")?)?;
        Ok(Self {
            dir,
            keys,
            lifetime,
            root,
            targets,
            snapshot_version: snapshot.version,
            timestamp_version: timestamp.version,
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

    /// Adds (or replaces) a package as `targets/<plugin id>/<file name>`. Takes effect at the
    /// next [`publish`](Self::publish). Returns the package path.
    pub fn add_package(
        &mut self,
        file_name: &str,
        bytes: &[u8],
        manifest: Manifest,
    ) -> Result<String> {
        if file_name.contains('/') {
            return Err(Error::new("repository.path.invalid").with("path", file_name));
        }
        let path = format!("{}/{file_name}", manifest.id());
        self.write(&format!("targets/{}", checked(&path)?), bytes)?;
        self.targets.targets.insert(
            path.clone(),
            Target {
                length: bytes.len() as u64,
                sha256: sha256_hex(bytes),
                manifest,
            },
        );
        Ok(path)
    }

    /// Withdraws a plugin version; clients disable it. Takes effect at the next publish.
    pub fn revoke(&mut self, id: &str, version: &semver::Version) {
        self.targets.revoked.insert(format!("{id}@{version}"));
    }

    /// Signs and writes new targets, snapshot and timestamp metadata.
    pub fn publish(&mut self, now: u64) -> Result<()> {
        let expires = now + self.lifetime;
        self.targets.version += 1;
        self.targets.expires = expires;
        let targets = sign(&self.targets, &[&self.keys.targets])?;
        self.snapshot_version += 1;
        let snapshot = SnapshotMeta {
            spec_version: SPEC_VERSION,
            version: self.snapshot_version,
            expires,
            targets: MetaRef {
                version: self.targets.version,
                length: targets.len() as u64,
                sha256: sha256_hex(&targets),
            },
        };
        let snapshot = sign(&snapshot, &[&self.keys.snapshot])?;
        // Readers fetch timestamp → snapshot → targets, so write them the other way round.
        self.write("targets.json", &targets)?;
        self.write("snapshot.json", &snapshot)?;
        self.write_timestamp(&snapshot, now)
    }

    fn write_timestamp(&mut self, snapshot: &[u8], now: u64) -> Result<()> {
        self.timestamp_version += 1;
        let timestamp = TimestampMeta {
            spec_version: SPEC_VERSION,
            version: self.timestamp_version,
            expires: now + self.lifetime,
            snapshot: MetaRef {
                version: self.snapshot_version,
                length: snapshot.len() as u64,
                sha256: sha256_hex(snapshot),
            },
        };
        let bytes = sign(&timestamp, &[&self.keys.timestamp])?;
        self.write("timestamp.json", &bytes)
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
        let root = RootMeta {
            spec_version: SPEC_VERSION,
            version: self.root.version + 1,
            expires: now + self.lifetime,
            roles: keys.roles(),
        };
        let signers: Vec<&KeyPair> = self.keys.root.iter().chain(keys.root.iter()).collect();
        let bytes = sign(&root, &signers)?;
        self.write(&format!("{}.root.json", root.version), &bytes)?;
        self.write("root.json", &bytes)?;
        self.root = root;
        self.keys = keys;
        self.publish(now)
    }
}

#[cfg(test)]
#[path = "local_test.rs"]
mod tests;
