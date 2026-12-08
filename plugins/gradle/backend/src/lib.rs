//! The Gradle plugin's code: the Gradle provider of the toolchains plugin, which finds the
//! Gradle distributions installed on this machine (see [`detect`]), those that can be
//! downloaded (see [`catalog`]) and the version a project asks for (see [`requirements`]).
//!
//! It contributes the extension `gradle` (implementation `gradle`) to the toolchains plugin's
//! point `org.devlive.devforge.toolchains.provider`. The toolchains plugin calls:
//!
//! - `detect` → `{toolchains: [..]}` in the toolchains plugin's shape;
//! - `remoteOptions` → `{vendors: [{id, name}], versions: [{major, earlyAccess}]}`;
//! - `listRemote` (a [`catalog::Query`]) → `{packages: [..]}`;
//! - `resolve` (`{id}`) → where the release is downloaded from and its SHA-256;
//! - `verify` (`{dir}`) → `{toolchain}`: the Gradle unpacked in `dir`;
//! - `requirements` (`{project}`) → `{requirements: [..]}`, strongest first.

pub mod catalog;
pub mod detect;
pub mod requirements;

use devforge_base::{Error, Result};
use devforge_process_sdk::{Host, Plugin};
use serde_json::{Value, json};

use crate::catalog::{Cache, Query};
use crate::detect::{Places, detect};

/// The Gradle plugin as the IDE runs it.
#[derive(Debug, Default)]
pub struct GradlePlugin {
    /// Where to look; this machine's unless a test says otherwise.
    places: Option<Places>,
    catalog: Cache,
}

#[derive(Debug, serde::Deserialize)]
struct DirArgs {
    dir: std::path::PathBuf,
}

#[derive(Debug, serde::Deserialize)]
struct ProjectArgs {
    project: std::path::PathBuf,
}

#[derive(Debug, serde::Deserialize)]
struct IdArgs {
    id: String,
}

fn parse<T: serde::de::DeserializeOwned>(args: Value) -> Result<T> {
    serde_json::from_value(args)
        .map_err(|error| Error::new("plugin.params.invalid").with("reason", error.to_string()))
}

/// The release list, read through the IDE.
fn fetch_list(host: &Host, url: &str) -> Result<String> {
    let read = host.fetch(url, None)?;
    if read.status != 200 {
        return Err(
            Error::new("gradle.catalog-unreachable").with("status", read.status.to_string())
        );
    }
    Ok(read.text)
}

impl GradlePlugin {
    pub fn new() -> Self {
        Self::default()
    }

    /// The plugin looking for Gradle in `places`.
    pub fn with_places(places: Places) -> Self {
        Self {
            places: Some(places),
            ..Self::default()
        }
    }

    fn releases(&mut self, host: &Host) -> Result<Vec<catalog::Release>> {
        let text = self
            .catalog
            .get(catalog::VERSIONS_URL, |url| fetch_list(host, url))?;
        catalog::parse_releases(&text)
    }
}

impl Plugin for GradlePlugin {
    fn call_extension(
        &mut self,
        host: &Host,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        match (implementation, method) {
            ("gradle", "detect") => {
                let places = self.places.clone().unwrap_or_else(Places::current);
                Ok(json!({ "toolchains": detect(&places) }))
            }
            ("gradle", "remoteOptions") => {
                let releases = self.releases(host)?;
                Ok(json!({
                    "vendors": catalog::vendors(),
                    "versions": catalog::majors(&releases),
                }))
            }
            ("gradle", "listRemote") => {
                let query: Query = if args.is_null() {
                    Query::default()
                } else {
                    parse(args)?
                };
                let releases = self.releases(host)?;
                Ok(json!({ "packages": catalog::packages(&releases, &query) }))
            }
            ("gradle", "resolve") => {
                let IdArgs { id } = parse(args)?;
                let resolved = catalog::resolve(&self.releases(host)?, &id)?;
                serde_json::to_value(resolved)
                    .map_err(|e| Error::new("plugin.result.invalid").with("reason", e.to_string()))
            }
            ("gradle", "requirements") => {
                let ProjectArgs { project } = parse(args)?;
                Ok(json!({ "requirements": requirements::read(&project) }))
            }
            ("gradle", "verify") => {
                let DirArgs { dir } = parse(args)?;
                Ok(json!({ "toolchain": detect::verify(&dir)? }))
            }
            _ => Err(Error::new("plugin.extension.unsupported")
                .with("implementation", implementation)
                .with("method", method)),
        }
    }
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
