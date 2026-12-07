//! The plugin repository protocol.
//!
//! A repository publishes plugin packages together with signed metadata in four roles (root,
//! timestamp, snapshot, targets), so clients detect tampered, replayed, frozen or mixed
//! metadata and revoked plugin versions. [`RepositoryClient`] verifies and updates the
//! metadata through a [`Transport`]; [`LocalTransport`] and [`RepositoryEditor`] read and
//! write repositories in a local directory, the layout a remote repository serves as well.

mod client;
mod local;
mod metadata;

pub use client::{
    MAX_SMALL_METADATA, MAX_TARGETS_METADATA, Offer, RepositoryClient, Transport, TrustedState,
};
pub use local::{LocalTransport, RepositoryEditor, RepositoryKeys};
pub use metadata::{
    KeySignature, MetaRef, Role, RoleKeys, RoleMeta, RootMeta, SPEC_VERSION, SignedFile,
    SnapshotMeta, Target, TargetsMeta, TimestampMeta, parse, sha256_hex, sign, verify_threshold,
};
