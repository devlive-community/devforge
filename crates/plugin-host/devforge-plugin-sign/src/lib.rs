//! Ed25519 signing and verification of plugin packages.
//!
//! An author signs the package's digest list; the marketplace countersigns packages it has
//! reviewed. Installing checks both against a [`TrustStore`] and yields a [`TrustLevel`] that
//! policy compares with what it requires (marketplace by default, less in developer mode).

mod key;
mod signature;

pub use key::{KeyPair, PublicKey};
pub use signature::{TrustLevel, TrustStore, Verified, countersign, sign_author, verify_package};
