//! The client side: updating trusted metadata from a repository and fetching packages.
//!
//! Update order: newer roots one version at a time, then timestamp, snapshot and targets,
//! each checked against what the previous one promised (version, length, sha256), signed by
//! the threshold of its role's keys, not expired and never older than what was trusted
//! before. The trusted metadata is kept by the caller between runs ([`TrustedState`]), so a
//! repository cannot roll a client back.

use devforge_base::{Error, Result};
use semver::Version;
use serde::{Deserialize, Serialize};

use crate::metadata::{
    MetaRef, Role, RoleMeta, RootMeta, SnapshotMeta, Target, TargetsMeta, TimestampMeta, parse,
    sha256_hex, verify_threshold,
};

/// Largest accepted root or timestamp document.
pub const MAX_SMALL_METADATA: u64 = 64 * 1024;
/// Largest accepted targets document when no snapshot names its length yet.
pub const MAX_TARGETS_METADATA: u64 = 64 * 1024 * 1024;
/// Root versions accepted in one update, against endless rotation.
const MAX_ROOT_ROTATIONS: u64 = 1024;

/// Reads repository files by path relative to the repository root.
pub trait Transport: Send + Sync {
    /// The file's bytes, `None` when it does not exist. More than `max_length` bytes is an
    /// error (`repository.too-large`).
    fn fetch(&self, path: &str, max_length: u64) -> Result<Option<Vec<u8>>>;
}

fn too_large(path: &str, max_length: u64) -> Error {
    Error::new("repository.too-large")
        .with("path", path)
        .with("limit", max_length)
}

pub(crate) fn not_found(path: &str) -> Error {
    Error::new("repository.not-found").with("path", path)
}

/// Metadata the client trusts, saved between runs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrustedState {
    pub root: RootMeta,
    pub timestamp: Option<TimestampMeta>,
    pub snapshot: Option<SnapshotMeta>,
    pub targets: Option<TargetsMeta>,
}

impl TrustedState {
    /// Starts from a root shipped with the IDE or configured by an administrator. It must be
    /// signed by its own root keys; expiry is checked at the first update.
    pub fn from_root(bytes: &[u8]) -> Result<Self> {
        let (root, file) = parse::<RootMeta>(bytes)?;
        verify_threshold(&root, Role::Root, &file)?;
        Ok(Self {
            root,
            timestamp: None,
            snapshot: None,
            targets: None,
        })
    }
}

/// A plugin version the repository offers.
#[derive(Debug, Clone, PartialEq)]
pub struct Offer {
    /// Package path below `targets/`.
    pub path: String,
    pub target: Target,
    pub revoked: bool,
}

impl Offer {
    pub fn version(&self) -> &Version {
        &self.target.manifest.plugin.version
    }
}

/// Talks to one repository.
pub struct RepositoryClient<T: Transport> {
    transport: T,
    state: TrustedState,
}

impl<T: Transport> std::fmt::Debug for RepositoryClient<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RepositoryClient")
            .field("root", &self.state.root.version)
            .finish_non_exhaustive()
    }
}

fn check_fresh<M: RoleMeta>(meta: &M, now: u64) -> Result<()> {
    if meta.expires() <= now {
        return Err(Error::new("repository.metadata.expired")
            .with("role", M::ROLE.name())
            .with("version", meta.version())
            .with("expires", meta.expires()));
    }
    Ok(())
}

fn check_not_older(role: Role, trusted: Option<u64>, offered: u64) -> Result<()> {
    match trusted {
        Some(trusted) if offered < trusted => Err(Error::new("repository.metadata.rollback")
            .with("role", role.name())
            .with("trusted", trusted)
            .with("offered", offered)),
        _ => Ok(()),
    }
}

fn check_ref(role: Role, reference: &MetaRef, bytes: &[u8]) -> Result<()> {
    if bytes.len() as u64 != reference.length {
        return Err(Error::new("repository.length-mismatch")
            .with("role", role.name())
            .with("expected", reference.length)
            .with("actual", bytes.len()));
    }
    if sha256_hex(bytes) != reference.sha256 {
        return Err(Error::new("repository.digest-mismatch").with("role", role.name()));
    }
    Ok(())
}

fn check_version(role: Role, expected: u64, actual: u64) -> Result<()> {
    if expected != actual {
        return Err(Error::new("repository.metadata.version-mismatch")
            .with("role", role.name())
            .with("expected", expected)
            .with("actual", actual));
    }
    Ok(())
}

impl<T: Transport> RepositoryClient<T> {
    pub fn new(transport: T, state: TrustedState) -> Self {
        Self { transport, state }
    }

    /// The metadata trusted now; save it after an update.
    pub fn state(&self) -> &TrustedState {
        &self.state
    }

    fn required(&self, path: &str, max_length: u64) -> Result<Vec<u8>> {
        self.transport
            .fetch(path, max_length)?
            .ok_or_else(|| not_found(path))
    }

    /// Brings the trusted metadata up to date as of `now` (unix seconds). On error the trusted
    /// metadata keeps everything verified before the failing step.
    pub fn update(&mut self, now: u64) -> Result<()> {
        self.update_root()?;
        check_fresh(&self.state.root, now)?;

        let bytes = self.required("timestamp.json", MAX_SMALL_METADATA)?;
        let (timestamp, file) = parse::<TimestampMeta>(&bytes)?;
        verify_threshold(&self.state.root, Role::Timestamp, &file)?;
        let trusted = self.state.timestamp.as_ref();
        check_not_older(
            Role::Timestamp,
            trusted.map(RoleMeta::version),
            timestamp.version,
        )?;
        check_not_older(
            Role::Snapshot,
            trusted.map(|t| t.snapshot.version),
            timestamp.snapshot.version,
        )?;
        check_fresh(&timestamp, now)?;
        let unchanged = trusted.is_some_and(|t| t.snapshot == timestamp.snapshot);
        self.state.timestamp = Some(timestamp.clone());
        if unchanged && self.state.targets.is_some() {
            return self.check_cached_fresh(now);
        }

        let bytes = self.required("snapshot.json", timestamp.snapshot.length)?;
        check_ref(Role::Snapshot, &timestamp.snapshot, &bytes)?;
        let (snapshot, file) = parse::<SnapshotMeta>(&bytes)?;
        verify_threshold(&self.state.root, Role::Snapshot, &file)?;
        check_version(Role::Snapshot, timestamp.snapshot.version, snapshot.version)?;
        let trusted = self.state.snapshot.as_ref();
        check_not_older(
            Role::Snapshot,
            trusted.map(RoleMeta::version),
            snapshot.version,
        )?;
        check_not_older(
            Role::Targets,
            trusted.map(|s| s.targets.version),
            snapshot.targets.version,
        )?;
        check_fresh(&snapshot, now)?;
        self.state.snapshot = Some(snapshot.clone());

        let bytes = self.required("targets.json", snapshot.targets.length)?;
        check_ref(Role::Targets, &snapshot.targets, &bytes)?;
        let (targets, file) = parse::<TargetsMeta>(&bytes)?;
        verify_threshold(&self.state.root, Role::Targets, &file)?;
        check_version(Role::Targets, snapshot.targets.version, targets.version)?;
        check_fresh(&targets, now)?;
        self.state.targets = Some(targets);
        Ok(())
    }

    fn check_cached_fresh(&self, now: u64) -> Result<()> {
        if let Some(snapshot) = &self.state.snapshot {
            check_fresh(snapshot, now)?;
        }
        if let Some(targets) = &self.state.targets {
            check_fresh(targets, now)?;
        }
        Ok(())
    }

    /// Follows `<n>.root.json` from the trusted version upwards. Each new root must carry the
    /// threshold of the previous root's keys and of its own.
    fn update_root(&mut self) -> Result<()> {
        for _ in 0..MAX_ROOT_ROTATIONS {
            let next = self.state.root.version + 1;
            let path = format!("{next}.root.json");
            let Some(bytes) = self.transport.fetch(&path, MAX_SMALL_METADATA)? else {
                return Ok(());
            };
            let (root, file) = parse::<RootMeta>(&bytes)?;
            verify_threshold(&self.state.root, Role::Root, &file)?;
            verify_threshold(&root, Role::Root, &file)?;
            check_version(Role::Root, next, root.version)?;
            // New keys may invalidate everything signed before.
            let rotated = root.roles != self.state.root.roles;
            self.state.root = root;
            if rotated {
                self.state.timestamp = None;
                self.state.snapshot = None;
                self.state.targets = None;
            }
        }
        Err(Error::new("repository.root.too-many-rotations"))
    }

    /// Every package of the trusted targets, revoked ones marked.
    pub fn offers(&self) -> Vec<Offer> {
        let Some(targets) = &self.state.targets else {
            return Vec::new();
        };
        targets
            .targets
            .iter()
            .map(|(path, target)| {
                let key = format!(
                    "{}@{}",
                    target.manifest.id(),
                    target.manifest.plugin.version
                );
                Offer {
                    path: path.clone(),
                    target: target.clone(),
                    revoked: targets.revoked.contains(&key),
                }
            })
            .collect()
    }

    /// Whether the trusted targets revoke this plugin version.
    pub fn is_revoked(&self, id: &str, version: &Version) -> bool {
        self.state
            .targets
            .as_ref()
            .is_some_and(|t| t.revoked.contains(&format!("{id}@{version}")))
    }

    /// Downloads a package listed in the trusted targets and checks its length and sha256.
    /// Revoked versions are refused.
    pub fn fetch_package(&self, path: &str) -> Result<Vec<u8>> {
        let offer = self
            .offers()
            .into_iter()
            .find(|offer| offer.path == path)
            .ok_or_else(|| Error::new("repository.target.unknown").with("path", path))?;
        if offer.revoked {
            return Err(Error::new("repository.target.revoked")
                .with("plugin", offer.target.manifest.id().as_str())
                .with("version", offer.version().to_string()));
        }
        let location = format!("targets/{path}");
        let bytes = self
            .transport
            .fetch(&location, offer.target.length)?
            .ok_or_else(|| not_found(&location))?;
        if bytes.len() as u64 != offer.target.length {
            return Err(Error::new("repository.length-mismatch")
                .with("path", path)
                .with("expected", offer.target.length)
                .with("actual", bytes.len()));
        }
        if sha256_hex(&bytes) != offer.target.sha256 {
            return Err(Error::new("repository.digest-mismatch").with("path", path));
        }
        Ok(bytes)
    }
}

pub(crate) fn check_length(path: &str, length: u64, max_length: u64) -> Result<()> {
    if length > max_length {
        Err(too_large(path, max_length))
    } else {
        Ok(())
    }
}

#[cfg(test)]
#[path = "client_test.rs"]
mod tests;
