//! `devforge-cli version`.

use devforge_base::{Error, Result};
use serde::Serialize;

/// Build information reported by `version`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VersionInfo {
    pub product: &'static str,
    pub version: &'static str,
    pub os: &'static str,
    pub arch: &'static str,
}

impl VersionInfo {
    pub fn current() -> Self {
        Self {
            product: "DevForge",
            version: env!("CARGO_PKG_VERSION"),
            os: std::env::consts::OS,
            arch: std::env::consts::ARCH,
        }
    }

    pub fn render_text(&self) -> String {
        format!(
            "{} {} ({}-{})",
            self.product, self.version, self.os, self.arch
        )
    }

    pub fn render_json(&self) -> Result<String> {
        serde_json::to_string_pretty(self).map_err(|err| {
            Error::new("cli.output.serialize-failed").with("reason", err.to_string())
        })
    }
}

pub fn run(json: bool) -> Result<()> {
    let info = VersionInfo::current();
    let output = if json {
        info.render_json()?
    } else {
        info.render_text()
    };
    println!("{output}");
    Ok(())
}

#[cfg(test)]
#[path = "version_test.rs"]
mod tests;
