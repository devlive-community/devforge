//! Finding and downloading releases.

use std::path::PathBuf;
use std::sync::Arc;

use devforge_base::Result;
use devforge_plugin_sign::{Fetch, Repository};
use semver::Version;

use crate::release::{Channel, Release, choose};

/// A release repository, read through a TUF client that trusts `root`.
pub struct UpdateClient {
    repository: Repository,
}

impl std::fmt::Debug for UpdateClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UpdateClient").finish_non_exhaustive()
    }
}

impl UpdateClient {
    /// `cache` keeps the checked metadata between runs, so rollbacks are caught after a
    /// restart; `now` gives Unix milliseconds.
    pub fn new(
        root: &[u8],
        fetch: Arc<dyn Fetch>,
        cache: Option<PathBuf>,
        now: impl Fn() -> u64 + Send + Sync + 'static,
    ) -> Result<Self> {
        Ok(Self {
            repository: Repository::new(root, fetch, cache, now)?,
        })
    }

    /// Reads the repository again and returns the newest release for `target` above
    /// `current` that `channel` is offered.
    pub fn check(
        &mut self,
        channel: Channel,
        current: &Version,
        target: &str,
    ) -> Result<Option<Release>> {
        self.repository.refresh()?;
        Ok(choose(&self.repository.targets(), channel, current, target))
    }

    /// The bytes of `release`, checked against the signed length and hashes.
    pub fn download(&self, release: &Release) -> Result<Vec<u8>> {
        self.repository.fetch_target(&release.path)
    }
}

#[cfg(test)]
#[path = "client_test.rs"]
mod tests;
