//! Ed25519 keys. Keys travel as lowercase hex: 64 characters for the 32-byte secret seed or
//! public key; a public key's hex is also its id.

use std::fmt;

use devforge_base::{Error, Result};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub(crate) fn unhex<const N: usize>(text: &str) -> Option<[u8; N]> {
    let text = text.trim();
    if text.len() != N * 2 || !text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return None;
    }
    let mut out = [0_u8; N];
    for (index, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[index * 2..index * 2 + 2], 16).ok()?;
    }
    Some(out)
}

/// A secret signing key. Its secret is wiped from memory when dropped.
pub struct KeyPair {
    key: SigningKey,
}

impl fmt::Debug for KeyPair {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("KeyPair")
            .field("public", &self.public())
            .finish_non_exhaustive()
    }
}

impl KeyPair {
    /// A new key from the operating system's random source.
    pub fn generate() -> Result<Self> {
        let mut seed = [0_u8; 32];
        getrandom::fill(&mut seed)
            .map_err(|e| Error::new("plugin.sign.random-failed").with("reason", e.to_string()))?;
        Ok(Self::from_seed(&seed))
    }

    pub fn from_seed(seed: &[u8; 32]) -> Self {
        Self {
            key: SigningKey::from_bytes(seed),
        }
    }

    /// Reads the hex form written by [`KeyPair::to_secret_hex`].
    pub fn from_secret_hex(text: &str) -> Result<Self> {
        unhex::<32>(text)
            .map(|seed| Self::from_seed(&seed))
            .ok_or_else(|| Error::new("plugin.sign.key-malformed"))
    }

    /// The secret seed as hex; store it as carefully as a password.
    pub fn to_secret_hex(&self) -> String {
        hex(self.key.as_bytes())
    }

    pub fn public(&self) -> PublicKey {
        PublicKey(self.key.verifying_key())
    }

    /// Signs `message`. Callers prefix their messages with a domain of their own, so a
    /// signature made for one purpose never verifies for another.
    pub fn sign(&self, message: &[u8]) -> [u8; 64] {
        self.key.sign(message).to_bytes()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct PublicKey(VerifyingKey);

impl PublicKey {
    pub fn from_hex(text: &str) -> Result<Self> {
        unhex::<32>(text)
            .and_then(|bytes| VerifyingKey::from_bytes(&bytes).ok())
            .map(Self)
            .ok_or_else(|| Error::new("plugin.sign.key-malformed"))
    }

    /// The hex form, which is also the key's id.
    pub fn to_hex(&self) -> String {
        hex(self.0.as_bytes())
    }

    /// Checks a signature made by [`KeyPair::sign`].
    pub fn verify(&self, message: &[u8], signature: &[u8; 64]) -> bool {
        // Strict verification also rejects weak keys and malleable signatures.
        self.0
            .verify_strict(message, &Signature::from_bytes(signature))
            .is_ok()
    }
}

impl fmt::Debug for PublicKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PublicKey({})", self.to_hex())
    }
}

impl fmt::Display for PublicKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

#[cfg(test)]
#[path = "key_test.rs"]
mod tests;
