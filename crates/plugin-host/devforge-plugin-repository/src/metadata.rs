//! Repository metadata. Four roles sign four documents, so a stolen online key or a replayed
//! old file cannot make a client accept a package the repository did not publish:
//!
//! - `root.json` names the keys and signature threshold of every role, root included; a new
//!   root (`<n>.root.json`) must be signed by the old root's keys and its own;
//! - `timestamp.json`, re-signed often, points at the current snapshot;
//! - `snapshot.json` points at the current targets;
//! - `targets.json` lists every package with its length and sha256, the plugin manifest, and
//!   the revoked plugin versions.
//!
//! Every document has a version that may never go back and an expiry time. A signature covers
//! a domain-separated prefix and the canonical JSON of the `signed` part (sorted object keys,
//! no whitespace).

use std::collections::{BTreeMap, BTreeSet};

use devforge_base::{Error, Result};
use devforge_plugin_manifest::Manifest;
use devforge_plugin_sign::{KeyPair, PublicKey};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// The version of the metadata format.
pub const SPEC_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Root,
    Timestamp,
    Snapshot,
    Targets,
}

impl Role {
    pub fn name(self) -> &'static str {
        match self {
            Self::Root => "root",
            Self::Timestamp => "timestamp",
            Self::Snapshot => "snapshot",
            Self::Targets => "targets",
        }
    }
}

/// Keys allowed to sign for a role, and how many of them must.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoleKeys {
    /// Public key hex, which is also the key id.
    pub keys: BTreeSet<String>,
    pub threshold: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct RootMeta {
    pub spec_version: u32,
    pub version: u64,
    /// Unix seconds.
    pub expires: u64,
    pub roles: BTreeMap<Role, RoleKeys>,
}

/// Where the next document is, and what it must be.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MetaRef {
    pub version: u64,
    pub length: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct TimestampMeta {
    pub spec_version: u32,
    pub version: u64,
    pub expires: u64,
    pub snapshot: MetaRef,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SnapshotMeta {
    pub spec_version: u32,
    pub version: u64,
    pub expires: u64,
    pub targets: MetaRef,
}

/// A published package.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub length: u64,
    pub sha256: String,
    pub manifest: Manifest,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct TargetsMeta {
    pub spec_version: u32,
    pub version: u64,
    pub expires: u64,
    /// Package path below `targets/` → package.
    pub targets: BTreeMap<String, Target>,
    /// Revoked plugin versions, as `<id>@<version>`.
    #[serde(default)]
    pub revoked: BTreeSet<String>,
}

/// What every role document has in common.
pub trait RoleMeta: Serialize + DeserializeOwned {
    const ROLE: Role;
    fn spec_version(&self) -> u32;
    fn version(&self) -> u64;
    fn expires(&self) -> u64;
}

macro_rules! role_meta {
    ($ty:ty, $role:expr) => {
        impl RoleMeta for $ty {
            const ROLE: Role = $role;
            fn spec_version(&self) -> u32 {
                self.spec_version
            }
            fn version(&self) -> u64 {
                self.version
            }
            fn expires(&self) -> u64 {
                self.expires
            }
        }
    };
}

role_meta!(RootMeta, Role::Root);
role_meta!(TimestampMeta, Role::Timestamp);
role_meta!(SnapshotMeta, Role::Snapshot);
role_meta!(TargetsMeta, Role::Targets);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeySignature {
    pub key: String,
    pub signature: String,
}

/// A signed document as stored.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignedFile {
    pub signed: serde_json::Value,
    pub signatures: Vec<KeySignature>,
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn unhex64(text: &str) -> Option<[u8; 64]> {
    if text.len() != 128 {
        return None;
    }
    let mut out = [0u8; 64];
    for (index, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(text.get(index * 2..index * 2 + 2)?, 16).ok()?;
    }
    Some(out)
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

fn malformed(role: Role, reason: impl ToString) -> Error {
    Error::new("repository.metadata.malformed")
        .with("role", role.name())
        .with("reason", reason.to_string())
}

/// What a signature of `role` covers.
fn message(role: Role, signed: &serde_json::Value) -> Vec<u8> {
    let mut bytes = format!("devforge.repository.{}.v1\n", role.name()).into_bytes();
    // `serde_json::Value` keeps object keys sorted, so this is canonical.
    bytes.extend(serde_json::to_vec(signed).expect("a JSON value always serializes"));
    bytes
}

/// Signs `meta` with each of `keys` and returns the file contents.
pub fn sign<T: RoleMeta>(meta: &T, keys: &[&KeyPair]) -> Result<Vec<u8>> {
    let signed = serde_json::to_value(meta).map_err(|e| malformed(T::ROLE, e))?;
    let message = message(T::ROLE, &signed);
    let signatures = keys
        .iter()
        .map(|key| KeySignature {
            key: key.public().to_hex(),
            signature: hex(&key.sign(&message)),
        })
        .collect();
    let mut bytes = serde_json::to_vec_pretty(&SignedFile { signed, signatures })
        .map_err(|e| malformed(T::ROLE, e))?;
    bytes.push(b'\n');
    Ok(bytes)
}

/// Parses a signed file without checking its signatures yet.
pub fn parse<T: RoleMeta>(bytes: &[u8]) -> Result<(T, SignedFile)> {
    let file: SignedFile = serde_json::from_slice(bytes).map_err(|e| malformed(T::ROLE, e))?;
    let meta: T = serde_json::from_value(file.signed.clone()).map_err(|e| malformed(T::ROLE, e))?;
    if meta.spec_version() != SPEC_VERSION {
        return Err(Error::new("repository.metadata.unsupported")
            .with("role", T::ROLE.name())
            .with("specVersion", meta.spec_version()));
    }
    Ok((meta, file))
}

/// Checks that at least the threshold of `role`'s keys in `root` signed `file`. Each key counts
/// once; signatures by other keys are ignored.
pub fn verify_threshold(root: &RootMeta, role: Role, file: &SignedFile) -> Result<()> {
    let keys = root
        .roles
        .get(&role)
        .ok_or_else(|| malformed(Role::Root, format!("no keys for {}", role.name())))?;
    if keys.threshold == 0 {
        return Err(malformed(
            Role::Root,
            format!("zero threshold for {}", role.name()),
        ));
    }
    let message = message(role, &file.signed);
    let mut valid = BTreeSet::new();
    for signature in &file.signatures {
        if !keys.keys.contains(&signature.key) || valid.contains(&signature.key) {
            continue;
        }
        let (Ok(key), Some(bytes)) = (
            PublicKey::from_hex(&signature.key),
            unhex64(&signature.signature),
        ) else {
            continue;
        };
        if key.verify(&message, &bytes) {
            valid.insert(signature.key.clone());
        }
    }
    if (valid.len() as u64) < u64::from(keys.threshold) {
        return Err(Error::new("repository.signature.threshold")
            .with("role", role.name())
            .with("valid", valid.len())
            .with("threshold", keys.threshold));
    }
    Ok(())
}

#[cfg(test)]
#[path = "metadata_test.rs"]
mod tests;
