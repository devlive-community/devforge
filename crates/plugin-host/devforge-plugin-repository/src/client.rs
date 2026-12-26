//! The client of a plugin repository.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use devforge_base::{Error, Result};
use devforge_plugin_manifest::Manifest;
use devforge_plugin_sign::{Fetch, REVOCATIONS, Repository, Revocations, RevokedPlugin};
use semver::Version;

/// What a package says of itself for people, by locale (`en`, `zh-CN`, …): `name`,
/// `description`.
pub type Texts = BTreeMap<String, BTreeMap<String, String>>;

/// A plugin version the repository offers.
#[derive(Debug, Clone, PartialEq)]
pub struct Offer {
    /// The package's target path, `<plugin id>/<file>.dfp`.
    pub path: String,
    pub length: u64,
    pub manifest: Manifest,
    pub texts: Texts,
    /// Why it is revoked, when it is.
    pub revoked: Option<String>,
}

impl Offer {
    pub fn version(&self) -> &Version {
        &self.manifest.plugin.version
    }

    /// Its text `key` (`name`, `description`) in `locale`, else in English.
    pub fn text(&self, locale: &str, key: &str) -> Option<&str> {
        [locale, "en"]
            .iter()
            .find_map(|l| self.texts.get(*l)?.get(key))
            .map(String::as_str)
    }
}

/// One repository, as far as its metadata has been checked.
#[derive(Debug)]
pub struct RepositoryClient {
    repository: Repository,
    revocations: Revocations,
}

impl RepositoryClient {
    /// A client trusting `root` (the root the IDE ships for this repository), keeping checked
    /// metadata in `cache` between runs. `now` gives Unix milliseconds.
    pub fn new(
        root: &[u8],
        fetch: Arc<dyn Fetch>,
        cache: Option<PathBuf>,
        now: impl Fn() -> u64 + Send + Sync + 'static,
    ) -> Result<Self> {
        Ok(Self {
            repository: Repository::new(root, fetch, cache, now)?,
            revocations: Revocations::default(),
        })
    }

    /// Brings the metadata and the revocation list up to date.
    pub fn update(&mut self) -> Result<()> {
        self.repository.refresh()?;
        self.revocations = self.repository.revocations()?;
        Ok(())
    }

    /// What the repository revokes, as of the last update.
    pub fn revocations(&self) -> &Revocations {
        &self.revocations
    }

    /// The revocation of version `version` of plugin `id`, if it is revoked.
    pub fn is_revoked(&self, id: &str, version: &Version) -> Option<&RevokedPlugin> {
        self.revocations.plugin(id, &version.to_string())
    }

    /// Every package of the repository, revoked ones marked; targets that are not packages
    /// (or whose manifest does not read) are left out.
    pub fn offers(&self) -> Vec<Offer> {
        self.repository
            .targets()
            .into_iter()
            .filter(|(path, _)| path != REVOCATIONS)
            .filter_map(|(path, target)| {
                let custom = target.custom?;
                let manifest: Manifest =
                    serde_json::from_value(custom.get("manifest")?.clone()).ok()?;
                let texts: Texts = custom
                    .get("texts")
                    .and_then(|t| serde_json::from_value(t.clone()).ok())
                    .unwrap_or_default();
                // A package lives under its plugin's id.
                if !path.starts_with(&format!("{}/", manifest.id())) {
                    return None;
                }
                let revoked = self
                    .revocations
                    .plugin(manifest.id().as_str(), &manifest.plugin.version.to_string())
                    .map(|r| r.reason.clone());
                Some(Offer {
                    path,
                    length: target.length,
                    manifest,
                    texts,
                    revoked,
                })
            })
            .collect()
    }

    /// The package `path`, checked against the metadata. `repository.target.unknown` for a
    /// path that is no package, `repository.target.revoked` for a revoked version.
    pub fn fetch_package(&self, path: &str) -> Result<Vec<u8>> {
        self.offer(path)?;
        self.repository.fetch_target(path)
    }

    /// Whether `bytes`, downloaded some other way, are the package `path`.
    pub fn check_package(&self, path: &str, bytes: &[u8]) -> Result<()> {
        self.offer(path)?;
        self.repository.check_target(path, bytes)
    }

    /// The package `path`, unless it is unknown or revoked (the errors of
    /// [`fetch_package`](Self::fetch_package)).
    pub fn offer(&self, path: &str) -> Result<Offer> {
        let offer = self
            .offers()
            .into_iter()
            .find(|offer| offer.path == path)
            .ok_or_else(|| Error::new("repository.target.unknown").with("path", path))?;
        if let Some(reason) = &offer.revoked {
            return Err(Error::new("repository.target.revoked")
                .with("plugin", offer.manifest.id().as_str())
                .with("version", offer.version().to_string())
                .with("reason", reason.clone()));
        }
        Ok(offer)
    }
}

#[cfg(test)]
#[path = "client_test.rs"]
mod tests;
