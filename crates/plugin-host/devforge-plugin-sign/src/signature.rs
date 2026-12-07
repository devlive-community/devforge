//! Package signatures: `META-INF/author.sig` and `META-INF/marketplace.sig` sign the package's
//! digest list (`META-INF/MANIFEST.sha256`), so they cover every file of the package.
//!
//! A signature file is JSON:
//!
//! ```json
//! {"schema":1,"algorithm":"ed25519","key":"<public key hex>","signature":"<hex>"}
//! ```
//!
//! The marketplace signature also names the author key it vouches for (`"author"`), so it
//! cannot be moved onto a package signed by someone else. Each role signs its own
//! domain-separated message, so one signature can never pass for the other.

use std::collections::BTreeSet;

use devforge_base::{Error, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::key::{KeyPair, PublicKey, hex, unhex};

const SCHEMA: u32 = 1;
const ALGORITHM: &str = "ed25519";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SignatureFile {
    schema: u32,
    algorithm: String,
    key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    author: Option<String>,
    signature: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    Author,
    Marketplace,
}

impl Role {
    fn name(self) -> &'static str {
        match self {
            Self::Author => "author",
            Self::Marketplace => "marketplace",
        }
    }
}

fn message(role: Role, digests: &[u8], author: Option<&PublicKey>) -> Vec<u8> {
    let mut text = format!(
        "devforge.plugin.{}.v1\n{}\n",
        role.name(),
        hex(&Sha256::digest(digests))
    );
    if let Some(author) = author {
        text.push_str(&author.to_hex());
        text.push('\n');
    }
    text.into_bytes()
}

fn encode(file: &SignatureFile) -> Vec<u8> {
    let mut bytes = serde_json::to_vec(file).expect("a signature file always serializes");
    bytes.push(b'\n');
    bytes
}

/// The author signature of a digest list.
pub fn sign_author(key: &KeyPair, digests: &[u8]) -> Vec<u8> {
    encode(&SignatureFile {
        schema: SCHEMA,
        algorithm: ALGORITHM.to_string(),
        key: key.public().to_hex(),
        author: None,
        signature: hex(&key.sign(&message(Role::Author, digests, None))),
    })
}

/// The marketplace countersignature of a package whose author signature is `author_signature`.
/// The author signature is checked first: the marketplace vouches only for what it verified.
pub fn countersign(key: &KeyPair, digests: &[u8], author_signature: &[u8]) -> Result<Vec<u8>> {
    let author = check(Role::Author, author_signature, digests, None)?;
    Ok(encode(&SignatureFile {
        schema: SCHEMA,
        algorithm: ALGORITHM.to_string(),
        key: key.public().to_hex(),
        author: Some(author.to_hex()),
        signature: hex(&key.sign(&message(Role::Marketplace, digests, Some(&author)))),
    }))
}

/// Parses and checks one signature file; returns its key.
fn check(
    role: Role,
    bytes: &[u8],
    digests: &[u8],
    author: Option<&PublicKey>,
) -> Result<PublicKey> {
    let malformed = || Error::new("plugin.sign.malformed").with("role", role.name());
    let file: SignatureFile = serde_json::from_slice(bytes).map_err(|_| malformed())?;
    if file.schema != SCHEMA || file.algorithm != ALGORITHM {
        return Err(Error::new("plugin.sign.unsupported")
            .with("role", role.name())
            .with("schema", file.schema)
            .with("algorithm", file.algorithm));
    }
    // Only a marketplace signature names an author.
    if (role == Role::Author) != file.author.is_none() {
        return Err(malformed());
    }
    let key = PublicKey::from_hex(&file.key).map_err(|_| malformed())?;
    let signature = unhex::<64>(&file.signature).ok_or_else(malformed)?;
    if let Some(author) = author
        && file.author.as_deref() != Some(author.to_hex().as_str())
    {
        return Err(Error::new("plugin.sign.author-mismatch"));
    }
    if !key.verify(&message(role, digests, author), &signature) {
        return Err(Error::new("plugin.sign.bad-signature").with("role", role.name()));
    }
    Ok(key)
}

/// How far a package is trusted, from least to most.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TrustLevel {
    Unsigned,
    /// Signed by an author key nobody vouches for: intact, but from anyone.
    SelfSigned,
    /// Signed by an author key the user or a policy trusts.
    TrustedAuthor,
    /// Countersigned by a trusted marketplace key.
    Marketplace,
}

impl TrustLevel {
    pub fn name(self) -> &'static str {
        match self {
            Self::Unsigned => "unsigned",
            Self::SelfSigned => "self-signed",
            Self::TrustedAuthor => "trusted-author",
            Self::Marketplace => "marketplace",
        }
    }
}

/// Keys the IDE trusts, and keys that must no longer be accepted.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TrustStore {
    marketplaces: BTreeSet<String>,
    authors: BTreeSet<String>,
    revoked: BTreeSet<String>,
}

impl TrustStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn trust_marketplace(&mut self, key: &PublicKey) -> &mut Self {
        self.marketplaces.insert(key.to_hex());
        self
    }

    pub fn trust_author(&mut self, key: &PublicKey) -> &mut Self {
        self.authors.insert(key.to_hex());
        self
    }

    /// A revoked key fails verification in any role.
    pub fn revoke(&mut self, key: &PublicKey) -> &mut Self {
        self.revoked.insert(key.to_hex());
        self
    }

    fn check_revoked(&self, role: Role, key: &PublicKey) -> Result<()> {
        if self.revoked.contains(&key.to_hex()) {
            return Err(Error::new("plugin.sign.key-revoked")
                .with("role", role.name())
                .with("key", key.to_hex()));
        }
        Ok(())
    }
}

/// The result of [`verify_package`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verified {
    pub level: TrustLevel,
    pub author: Option<PublicKey>,
    pub marketplace: Option<PublicKey>,
}

impl Verified {
    /// `plugin.sign.insufficient` unless the package reaches `required`.
    pub fn require(&self, required: TrustLevel) -> Result<()> {
        if self.level >= required {
            Ok(())
        } else {
            Err(Error::new("plugin.sign.insufficient")
                .with("required", required.name())
                .with("actual", self.level.name()))
        }
    }
}

/// Checks the signatures of a package against its digest list. A signature that is present
/// must be valid, made with a key that is not revoked; a marketplace signature also needs an
/// author signature and a trusted marketplace key. Missing signatures only lower the level.
pub fn verify_package(
    digests: &[u8],
    author_signature: Option<&[u8]>,
    marketplace_signature: Option<&[u8]>,
    trust: &TrustStore,
) -> Result<Verified> {
    let author = match author_signature {
        Some(bytes) => {
            let key = check(Role::Author, bytes, digests, None)?;
            trust.check_revoked(Role::Author, &key)?;
            Some(key)
        }
        None => None,
    };
    let marketplace = match marketplace_signature {
        Some(bytes) => {
            let author = author
                .as_ref()
                .ok_or_else(|| Error::new("plugin.sign.author-missing"))?;
            let key = check(Role::Marketplace, bytes, digests, Some(author))?;
            trust.check_revoked(Role::Marketplace, &key)?;
            if !trust.marketplaces.contains(&key.to_hex()) {
                return Err(Error::new("plugin.sign.untrusted-key")
                    .with("role", Role::Marketplace.name())
                    .with("key", key.to_hex()));
            }
            Some(key)
        }
        None => None,
    };
    let level = match (&author, &marketplace) {
        (_, Some(_)) => TrustLevel::Marketplace,
        (Some(key), None) if trust.authors.contains(&key.to_hex()) => TrustLevel::TrustedAuthor,
        (Some(_), None) => TrustLevel::SelfSigned,
        (None, None) => TrustLevel::Unsigned,
    };
    Ok(Verified {
        level,
        author,
        marketplace,
    })
}

#[cfg(test)]
#[path = "signature_test.rs"]
mod tests;
