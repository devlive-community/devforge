//! Ed25519 signing and verification of plugin packages, and the repository they come from.
//!
//! An author signs the package's digest list; the marketplace countersigns packages it has
//! reviewed. Installing checks both against a [`TrustStore`] and yields a [`TrustLevel`] that
//! policy compares with what it requires (marketplace by default, less in developer mode).
//!
//! The marketplace publishes its packages and its revocation list through a TUF repository
//! ([`Repository`]), so that what it serves can be neither forged, rolled back, frozen nor
//! mixed from different moments.

mod canonical;
mod key;
mod revocation;
mod signature;
mod tuf;

pub use canonical::canonical;
pub use key::{KeyPair, PublicKey};
pub use revocation::{REVOCATIONS, Revocations, RevokedKey, RevokedPlugin};
pub use signature::{TrustLevel, TrustStore, Verified, countersign, sign_author, verify_package};
pub use tuf::{
    Fetch, Repository, Target, format_utc, key_id, key_object, parse_utc, sign_metadata,
};
