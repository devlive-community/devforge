//! The Maven plugin's code: the Maven provider of the toolchains plugin, which finds the Maven
//! distributions installed on this machine (see [`detect`]), those that can be downloaded (see
//! [`catalog`]) and the version a project asks for (see [`requirements`]).
//!
//! It contributes the extension `maven` (implementation `maven`) to the toolchains plugin's
//! point `org.devlive.devforge.toolchains.provider`. The toolchains plugin calls:
//!
//! - `detect` → `{toolchains: [..]}` in the toolchains plugin's shape;
//! - `remoteOptions` → `{vendors: [{id, name}], versions: [{major, earlyAccess}]}`;
//! - `listRemote` (a [`catalog::Query`]) → `{packages: [..]}`;
//! - `resolve` (`{id}`) → where the release is downloaded from and its SHA-512;
//! - `verify` (`{dir}`) → `{toolchain}`: the Maven unpacked in `dir`;
//! - `requirements` (`{project}`) → `{requirements: [..]}`, strongest first.
//!
//! It also imports Maven projects: the extension `maven` (implementation `maven-import`) of the
//! platform's point `org.devlive.devforge.platform.projectImporter` answers `import`
//! (`{project}`) with the project's model read from its POM files (see [`import`]).

pub mod catalog;
pub mod detect;
pub mod import;
pub mod pom;
pub mod requirements;
pub mod xml;

use devforge_base::{Error, Result};
use devforge_process_sdk::{Host, Plugin};
use serde_json::{Value, json};

use crate::catalog::{Cache, Query};
use crate::detect::{Places, detect};

/// The Maven plugin as the IDE runs it.
#[derive(Debug, Default)]
pub struct MavenPlugin {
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
        return Err(Error::new("maven.catalog-unreachable").with("status", read.status.to_string()));
    }
    Ok(read.text)
}

/// A file that may not be there: `None` unless it is.
fn fetch_file(host: &Host, url: &str) -> Result<Option<String>> {
    let read = host.fetch(url, None)?;
    Ok((read.status == 200).then_some(read.text))
}

impl MavenPlugin {
    pub fn new() -> Self {
        Self::default()
    }

    /// The plugin looking for Maven in `places`.
    pub fn with_places(places: Places) -> Self {
        Self {
            places: Some(places),
            ..Self::default()
        }
    }

    fn versions(&mut self, host: &Host) -> Result<Vec<catalog::Version>> {
        let text = self
            .catalog
            .get(&catalog::metadata_url(), |url| fetch_list(host, url))?;
        catalog::parse_versions(&text)
    }
}

impl Plugin for MavenPlugin {
    fn call_extension(
        &mut self,
        host: &Host,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        match (implementation, method) {
            ("maven", "detect") => {
                let places = self.places.clone().unwrap_or_else(Places::current);
                Ok(json!({ "toolchains": detect(&places) }))
            }
            ("maven", "remoteOptions") => {
                let versions = self.versions(host)?;
                Ok(json!({
                    "vendors": catalog::vendors(),
                    "versions": catalog::majors(&versions),
                }))
            }
            ("maven", "listRemote") => {
                let query: Query = if args.is_null() {
                    Query::default()
                } else {
                    parse(args)?
                };
                let versions = self.versions(host)?;
                Ok(json!({ "packages": catalog::packages(&versions, &query) }))
            }
            ("maven", "resolve") => {
                let IdArgs { id } = parse(args)?;
                let resolved = catalog::resolve(&id, cfg!(windows), |url| fetch_file(host, url))?;
                serde_json::to_value(resolved)
                    .map_err(|e| Error::new("plugin.result.invalid").with("reason", e.to_string()))
            }
            ("maven", "requirements") => {
                let ProjectArgs { project } = parse(args)?;
                Ok(json!({ "requirements": requirements::read(&project) }))
            }
            ("maven", "verify") => {
                let DirArgs { dir } = parse(args)?;
                Ok(json!({ "toolchain": detect::verify(&dir)? }))
            }
            ("maven-import", "import") => {
                let ProjectArgs { project } = parse(args)?;
                let home = std::env::var_os("HOME")
                    .or_else(|| std::env::var_os("USERPROFILE"))
                    .map(std::path::PathBuf::from);
                import::import_project(&project, home.as_deref())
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
