//! Programs a plugin needs and the user may not have: what the plugins share that download them
//! once the user agreed.
//!
//! - [`Package`] is a file to download, such as a release of a language server: asked about,
//!   downloaded with its checksum, unpacked into the plugin's data folder;
//! - [`Servers`] starts a language server that is not there yet: it gets it as a task, starts it
//!   where it was wanted, and after a refusal says what is missing, with a button to get it;
//! - [`Releases`] and [`Managed`] offer SDKs for the toolchains plugin to install: those their
//!   makers release, and those the package manager of the system brings;
//! - [`archive`] unpacks archives safely.
//!
//! The texts `task.prepare` (`{name}`), `task.prepare.download`, `task.prepare.unpack` and
//! `missing.download` are the plugin's own.

pub mod archive;
mod managers;
mod package;
pub mod releases;
mod servers;

pub use managers::Managed;
pub use package::{Package, allowed, latest_release};
pub use releases::{Release, Releases, Sum};
pub use servers::Servers;

use devforge_base::Error;

/// Whether `error` says the user, or their settings, did not want a download.
pub fn refused(error: &Error) -> bool {
    matches!(
        error.code(),
        "download.declined" | "download.not-allowed" | "download.unasked"
    )
}
