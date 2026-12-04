//! Foundation types shared by every DevForge crate.
//!
//! Rust code never produces user-facing text. Failures travel as an [`Error`] made of a stable
//! machine-readable code plus parameters; the frontend owns translation.

pub mod error;

pub use error::{Error, ParamValue, Result};
