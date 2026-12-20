//! Application updates.
//!
//! Releases are published in a TUF repository (the same standard metadata as plugin
//! repositories, see `devforge-plugin-sign`), one target per platform build:
//!
//! ```text
//! app/<os>-<arch>/<version>/<file>      e.g. app/macos-aarch64/1.4.0/DevForge.app.tar.gz
//! custom: { "release": { "version": "1.4.0", "channel": "stable" | "beta" | "nightly",
//!                        "format": "macApp" | "windowsInstaller" | "appImage",
//!                        "notes": { "en": "…", "zh-CN": "…" } } }
//! ```
//!
//! A user on a channel sees its releases and those of steadier channels ([`Channel::accepts`]).
//! [`UpdateClient`] finds the newest release above the running version and downloads it,
//! checked against the signed metadata; [`stage`] unpacks it beside nothing the running
//! application uses, and [`apply`] puts it in place of the [`Installation`] when the
//! application quits.

mod client;
mod install;
mod release;

pub use client::UpdateClient;
pub use install::{Applied, Installation, apply, stage};
pub use release::{Channel, Format, Release, choose, current_target};
