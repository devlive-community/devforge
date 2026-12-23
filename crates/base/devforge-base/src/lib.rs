//! Foundation types shared by every DevForge crate.
//!
//! Rust code never produces user-facing text. Failures travel as an [`Error`] made of a stable
//! machine-readable code plus parameters; the frontend owns translation.

pub mod cancel;
pub mod error;
pub mod id;
pub mod path;
pub mod programs;

pub use cancel::CancellationToken;
pub use error::{Error, ParamValue, Result};
pub use id::{FileId, ModuleId, PluginId, ProjectId};
