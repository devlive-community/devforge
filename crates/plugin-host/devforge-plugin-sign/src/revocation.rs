//! What a plugin repository revokes, published as its target [`REVOCATIONS`] (so it is signed
//! and checked like any file of the repository):
//!
//! ```json
//! {"schema": 1,
//!  "plugins": [{"id": "org.example.tool", "versions": ["1.2.0"], "reason": "malware"}],
//!  "keys": [{"key": "<public key hex>", "reason": "key-compromised"}]}
//! ```
//!
//! A revoked plugin version (`"*"` for every version) is to be disabled where it is installed
//! and never installed again; a revoked key fails every signature it made ([`TrustStore`]).

use devforge_base::{Error, Result};
use serde::{Deserialize, Serialize};

use crate::key::PublicKey;
use crate::signature::TrustStore;

/// The target holding the revocation list.
pub const REVOCATIONS: &str = "revocations.json";

/// A plugin's revoked versions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RevokedPlugin {
    pub id: String,
    /// Exact versions, or `"*"` for all of them.
    pub versions: Vec<String>,
    /// A short code saying why (`malware`, `vulnerability`, …), for the notice shown.
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RevokedKey {
    /// The public key, hex.
    pub key: String,
    pub reason: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Revocations {
    #[serde(default)]
    pub plugins: Vec<RevokedPlugin>,
    #[serde(default)]
    pub keys: Vec<RevokedKey>,
}

#[derive(Deserialize)]
struct File {
    schema: u32,
    #[serde(flatten)]
    revocations: Revocations,
}

impl Revocations {
    /// The list in `bytes`. `tuf.revocations-malformed` when it is not one, or not of schema 1.
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let file: File = serde_json::from_slice(bytes)
            .map_err(|e| Error::new("tuf.revocations-malformed").with("reason", e.to_string()))?;
        if file.schema != 1 {
            return Err(Error::new("tuf.revocations-malformed").with("schema", file.schema));
        }
        Ok(file.revocations)
    }

    /// The revocation of version `version` of plugin `id`, if it is revoked.
    pub fn plugin(&self, id: &str, version: &str) -> Option<&RevokedPlugin> {
        self.plugins.iter().find(|revoked| {
            revoked.id == id && revoked.versions.iter().any(|v| v == "*" || v == version)
        })
    }

    /// Makes `trust` refuse the revoked keys (ones that are not keys at all are skipped).
    pub fn apply(&self, trust: &mut TrustStore) {
        for revoked in &self.keys {
            if let Ok(key) = PublicKey::from_hex(&revoked.key) {
                trust.revoke(&key);
            }
        }
    }
}

#[cfg(test)]
#[path = "revocation_test.rs"]
mod tests;
