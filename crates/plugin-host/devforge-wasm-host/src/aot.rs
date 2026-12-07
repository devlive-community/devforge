//! Ahead-of-time compilation cache for plugin components.
//!
//! Compiling a component is the slow part of loading a WASM plugin. The compiled code is kept
//! in `<dir>/<component sha256>-<engine hash>.cwasm`, where the engine hash covers the
//! wasmtime version, the engine configuration and the CPU features, so a cache entry is only
//! ever loaded by an engine that can run it. Each file starts with the sha256 of the rest,
//! checked before the code is loaded; a damaged or unloadable entry is compiled again and
//! replaced. Writes go through a temporary file and a rename.

use std::collections::BTreeSet;
use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use devforge_base::{Error, Result};
use sha2::{Digest, Sha256};
use wasmtime::component::Component;

use crate::instance::WasmEngine;

const EXTENSION: &str = "cwasm";
const CHECKSUM_LEN: usize = 32;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn io_error(path: &Path, error: &io::Error) -> Error {
    Error::new("wasm.cache.io")
        .with("path", path.display().to_string())
        .with("reason", error.to_string())
}

/// Where compiled components are kept.
#[derive(Debug)]
pub struct AotCache {
    dir: PathBuf,
    counter: AtomicU64,
}

/// How a component was obtained.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CacheOutcome {
    /// Loaded from the cache.
    Hit,
    /// Compiled and stored.
    Compiled,
}

impl AotCache {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            counter: AtomicU64::new(0),
        }
    }

    /// `data_dir/devforge/cache/wasm`.
    pub fn under(data_dir: &Path) -> Self {
        Self::new(data_dir.join("devforge").join("cache").join("wasm"))
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The cache key of `bytes` compiled by `engine`.
    pub fn key(engine: &WasmEngine, bytes: &[u8]) -> String {
        let mut hasher = DefaultHasher::new();
        engine
            .engine()
            .precompile_compatibility_hash()
            .hash(&mut hasher);
        format!("{}-{:016x}", hex(&Sha256::digest(bytes)), hasher.finish())
    }

    fn path(&self, key: &str) -> PathBuf {
        self.dir.join(format!("{key}.{EXTENSION}"))
    }

    /// The component for `bytes`: loaded from the cache when an entry is there and sound,
    /// otherwise compiled and stored. A cache that cannot be written is only logged.
    pub fn compile(&self, engine: &WasmEngine, bytes: &[u8]) -> Result<(Component, CacheOutcome)> {
        let key = Self::key(engine, bytes);
        let path = self.path(&key);
        if let Some(component) = self.load(engine, &path) {
            return Ok((component, CacheOutcome::Hit));
        }
        let compiled = engine
            .engine()
            .precompile_component(bytes)
            .map_err(|e| Error::new("wasm.component.invalid").with("reason", format!("{e:#}")))?;
        let component = deserialize(engine, &compiled)
            .map_err(|e| Error::new("wasm.component.invalid").with("reason", format!("{e:#}")))?;
        if let Err(error) = self.store(&path, &compiled) {
            tracing::warn!(code = error.code(), "could not cache a compiled component");
        }
        Ok((component, CacheOutcome::Compiled))
    }

    fn load(&self, engine: &WasmEngine, path: &Path) -> Option<Component> {
        let data = fs::read(path).ok()?;
        let (checksum, code) = data.split_at_checked(CHECKSUM_LEN)?;
        if Sha256::digest(code).as_slice() != checksum {
            tracing::warn!(path = %path.display(), "discarding a damaged compiled component");
            return None;
        }
        deserialize(engine, code)
            .inspect_err(|e| {
                tracing::warn!(path = %path.display(), reason = %e, "discarding a compiled component that does not load");
            })
            .ok()
    }

    fn store(&self, path: &Path, code: &[u8]) -> Result<()> {
        fs::create_dir_all(&self.dir).map_err(|e| io_error(&self.dir, &e))?;
        let temp = self.dir.join(format!(
            ".tmp-{}-{}",
            std::process::id(),
            self.counter.fetch_add(1, Ordering::Relaxed)
        ));
        let mut data = Sha256::digest(code).to_vec();
        data.extend_from_slice(code);
        let written = fs::write(&temp, data).and_then(|()| fs::rename(&temp, path));
        if let Err(error) = written {
            let _ = fs::remove_file(&temp);
            return Err(io_error(path, &error));
        }
        Ok(())
    }

    /// Removes every entry whose key is not in `keep`, and leftover temporary files. Returns
    /// how many files were removed.
    pub fn retain(&self, keep: &BTreeSet<String>) -> Result<usize> {
        let listing = match fs::read_dir(&self.dir) {
            Ok(listing) => listing,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(0),
            Err(error) => return Err(io_error(&self.dir, &error)),
        };
        let mut removed = 0;
        for entry in listing.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let kept = name
                .strip_suffix(&format!(".{EXTENSION}"))
                .is_some_and(|key| keep.contains(key));
            if !kept {
                let path = entry.path();
                fs::remove_file(&path).map_err(|e| io_error(&path, &e))?;
                removed += 1;
            }
        }
        Ok(removed)
    }
}

/// Loads compiled code produced by `precompile_component` of a compatible engine.
#[allow(unsafe_code)]
fn deserialize(engine: &WasmEngine, code: &[u8]) -> wasmtime::Result<Component> {
    // SAFETY: the bytes are machine code wasmtime produced itself: either just now, or stored
    // in the user's cache under a key that includes the engine's compatibility hash and
    // checked against the sha256 written with them. wasmtime also refuses code from an
    // incompatible engine or version. Only someone who can already write to the user's data
    // directory could substitute other code.
    unsafe { Component::deserialize(engine.engine(), code) }
}

#[cfg(test)]
#[path = "aot_test.rs"]
mod tests;
