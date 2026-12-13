//! Shared indexes plugins mount in a project: bundles of the indexes they compute, built once
//! for a library that does not change (a JDK, an artifact) and kept in the shared index folder
//! (see [`devforge_index::SharedIndex`]).
//!
//! A plugin asks where the bundle of a key lives and which versions its indexes have now with
//! `index/shared/locate` (`{key}` → `{path, present, versions}`), builds it there when it is
//! not, and mounts it in a project with `index/shared/mount` (`{root, key, base?}` →
//! `{mounted}`). A bundle names its files relative to where it was built from; `base` says
//! which folder that is here (a JDK's home, say), so goto opens them (see
//! [`SharedMounts::resolve`]).
//! A bundle not on this machine is downloaded first from `<indexes.sharedUrl>/<key>.dfsi`
//! when that setting names a server; `mounted` is false when there is none, it has no such
//! bundle or the one there cannot be read, and the plugin may build it itself.
//!
//! What a bundle holds joins what the project's own indexes hold, for the plugin's
//! `index/get` and `index/keys` and for goto: of the indexes its plugin computes, at the
//! version they have now.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use devforge_base::{Error, Result};
use devforge_index::{SharedIndex, valid_shared_key};

use crate::sessions::lock;

/// Where bundles are kept, under the application's data folder.
pub const SHARED_DIR: &str = "shared-index";
/// The setting naming the server bundles are downloaded from.
pub const SHARED_URL_KEY: &str = "indexes.sharedUrl";
/// The extension of a bundle.
const EXTENSION: &str = "dfsi";

/// Fetches the bundle of a key to a path; false when there is none to fetch.
pub type Fetch = Box<dyn Fn(&str, &Path) -> Result<bool> + Send + Sync>;

/// The bundles mounted in each project.
#[derive(Default)]
pub struct SharedMounts {
    dir: Mutex<Option<PathBuf>>,
    /// Bundles read, by key: projects mounting the same one share it.
    loaded: Mutex<HashMap<String, Arc<SharedIndex>>>,
    mounts: Mutex<HashMap<PathBuf, BTreeMap<String, Arc<SharedIndex>>>>,
    /// The folder a mounted bundle's file paths are relative to, by project and bundle key.
    bases: Mutex<HashMap<(PathBuf, String), PathBuf>>,
    fetch: OnceLock<Fetch>,
}

impl std::fmt::Debug for SharedMounts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SharedMounts")
            .field("dir", &*lock(&self.dir))
            .field("loaded", &lock(&self.loaded).len())
            .finish_non_exhaustive()
    }
}

impl SharedMounts {
    /// Keeps bundles in `dir`.
    pub fn set_dir(&self, dir: PathBuf) {
        *lock(&self.dir) = Some(dir);
    }

    /// How bundles not on this machine are fetched.
    pub fn set_fetch(&self, fetch: impl Fn(&str, &Path) -> Result<bool> + Send + Sync + 'static) {
        let _ = self.fetch.set(Box::new(fetch));
    }

    /// Where the bundle of `key` lives; `index.shared.key-invalid` for a key that cannot name
    /// one, `index.unavailable` before the folder is set.
    pub fn location(&self, key: &str) -> Result<PathBuf> {
        if !valid_shared_key(key) {
            return Err(Error::new("index.shared.key-invalid").with("key", key));
        }
        let dir = lock(&self.dir)
            .clone()
            .ok_or_else(|| Error::new("index.unavailable"))?;
        Ok(dir.join(format!("{key}.{EXTENSION}")))
    }

    /// Mounts the bundle of `key` in the project at `root`, fetching it first when it is not
    /// on this machine; false when there is none to mount. A bundle that cannot be read is
    /// deleted, so the next mount fetches or the plugin builds it again.
    pub fn mount(&self, root: &Path, key: &str) -> Result<bool> {
        let path = self.location(key)?;
        let bundle = match self.load(key, &path)? {
            Some(bundle) => bundle,
            None => return Ok(false),
        };
        lock(&self.mounts)
            .entry(root.to_path_buf())
            .or_default()
            .insert(key.to_string(), bundle);
        Ok(true)
    }

    fn load(&self, key: &str, path: &Path) -> Result<Option<Arc<SharedIndex>>> {
        if let Some(bundle) = lock(&self.loaded).get(key) {
            return Ok(Some(Arc::clone(bundle)));
        }
        if !path.is_file() {
            let fetched = match self.fetch.get() {
                Some(fetch) => fetch(key, path).unwrap_or_else(|error| {
                    tracing::warn!(key, %error, "a shared index was not downloaded");
                    false
                }),
                None => false,
            };
            if !fetched || !path.is_file() {
                return Ok(None);
            }
        }
        match SharedIndex::open(path) {
            Ok(bundle) if bundle.key() == key => {
                let bundle = Arc::new(bundle);
                lock(&self.loaded).insert(key.to_string(), Arc::clone(&bundle));
                Ok(Some(bundle))
            }
            outcome => {
                let reason = outcome
                    .err()
                    .map_or("another key".into(), |e| e.to_string());
                tracing::warn!(key, %reason, "a shared index cannot be read and is deleted");
                let _ = std::fs::remove_file(path);
                Ok(None)
            }
        }
    }

    /// Unmounts the bundle of `key` from the project at `root`.
    pub fn unmount(&self, root: &Path, key: &str) {
        if let Some(mounted) = lock(&self.mounts).get_mut(root) {
            mounted.remove(key);
        }
    }

    /// The bundles mounted in the project at `root`.
    /// Says the file paths of bundle `key` mounted in the project at `root` are relative to
    /// the folder `base` (a JDK's home, say).
    pub fn set_base(&self, root: &Path, key: &str, base: &Path) {
        lock(&self.bases).insert((root.to_path_buf(), key.to_string()), base.to_path_buf());
    }

    /// Where file `path` of `bundle`, mounted in the project at `root`, is: `scheme:rel`
    /// becomes `scheme:///<base>/rel` and a plain relative path `<base>/rel`, when the bundle
    /// was given a base; the path as it is otherwise.
    pub fn resolve(&self, root: &Path, bundle: &SharedIndex, path: &str) -> String {
        let bases = lock(&self.bases);
        let Some(base) = bases.get(&(root.to_path_buf(), bundle.key().to_string())) else {
            return path.to_string();
        };
        let base = base.display().to_string().replace('\\', "/");
        let base = base.trim_end_matches('/');
        match path.split_once(':') {
            Some((scheme, rest))
                if !rest.starts_with("//")
                    && !scheme.is_empty()
                    && scheme.chars().all(|c| c.is_ascii_lowercase()) =>
            {
                let rest = rest.trim_start_matches('/');
                let base = base.trim_start_matches('/');
                format!("{scheme}:///{base}/{rest}")
            }
            _ if Path::new(path).is_absolute() => path.to_string(),
            _ => format!("{base}/{path}"),
        }
    }

    pub fn mounted(&self, root: &Path) -> Vec<Arc<SharedIndex>> {
        lock(&self.mounts)
            .get(root)
            .map(|mounted| mounted.values().cloned().collect())
            .unwrap_or_default()
    }
}

#[cfg(test)]
#[path = "shared_indexes_test.rs"]
mod tests;
