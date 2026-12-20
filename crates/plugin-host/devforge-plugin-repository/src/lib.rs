//! Plugin repositories: what a marketplace (or a company mirror, or a folder shipped with an
//! offline installer) publishes, read and written as a TUF repository.
//!
//! The metadata is standard TUF 1.0 (see `devforge_plugin_sign::Repository`), so a repository
//! can be published with any TUF tooling. On top of it:
//!
//! - each package is a target `<plugin id>/<file>.dfp` whose `custom.manifest` is the plugin's
//!   manifest, so a client knows what it offers without downloading packages;
//! - the revocation list is the target `revocations.json` (`devforge_plugin_sign::Revocations`).
//!
//! [`RepositoryClient`] lists the offers and fetches packages; [`LocalTransport`] and
//! [`RepositoryEditor`] read and write repositories in a local directory, the layout a remote
//! repository serves as well.

mod client;
mod local;

pub use client::{Offer, RepositoryClient, Texts};
pub use local::{LocalTransport, RepositoryEditor, RepositoryKeys};
