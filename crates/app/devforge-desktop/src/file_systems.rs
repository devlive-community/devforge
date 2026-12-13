//! File systems plugins contribute: a scheme whose files a plugin's code reads, such as
//! decompiled sources. A plugin contributes to [`FILE_SYSTEM_POINT`]:
//!
//! ```toml
//! [[extensions."org.devlive.devforge.platform.fileSystem"]]
//! scheme = "decompiled"
//! impl = "decompiler"
//! # Files of these names open through the scheme, as `.java` files.
//! opens = ["*.class"]
//! extension = "java"
//! ```
//!
//! The core reads a file of the scheme by calling the implementation's `read` (`{path}`, the
//! path's text form) → `{text}`. Such files are read-only. A file whose name matches one of
//! `opens` opens as the scheme's file standing for it (see [`FileSystems::opened_as`]):
//! `<scheme>:///<its scheme><its path>`, with its extension replaced by `extension` when one
//! is given, so `jar:///libs/a.jar!/org/A.class` opens as
//! `decompiled:///jar/libs/a.jar!/org/A.java`.

use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use devforge_base::{Error, PluginId, Result};
use devforge_plugin_manager::glob_matches;
use devforge_vfs::{DirEntry, FileKind, FileSystemProvider, Metadata, Scheme, Vfs, VfsPath};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::sessions::lock;

/// The extension point plugins contribute file systems to.
pub const FILE_SYSTEM_POINT: &str = "org.devlive.devforge.platform.fileSystem";
/// What a file system's code is asked for a file's text.
pub const READ: &str = "read";
/// The longest a file system's code may take to give a file.
pub const READ_TIMEOUT: Duration = Duration::from_secs(60);

/// Calls a plugin's code: plugin, implementation, method, arguments, timeout.
pub type Caller =
    Arc<dyn Fn(&PluginId, &str, &str, &Value, Duration) -> Result<Value> + Send + Sync>;

/// A file system a plugin contributes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileSystemDef {
    pub plugin: PluginId,
    pub scheme: String,
    pub implementation: String,
    /// Names (globs such as `*.class`) of files that open through the scheme.
    pub opens: Vec<String>,
    /// The extension the files standing for those take.
    pub extension: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Payload {
    scheme: String,
    #[serde(rename = "impl")]
    implementation: String,
    #[serde(default)]
    opens: Vec<String>,
    #[serde(default)]
    extension: Option<String>,
}

/// Schemes the core serves itself, which no plugin may take.
const RESERVED: &[&str] = &[Scheme::FILE, Scheme::UNTITLED];

/// The file system `plugin` contributes in `payload`.
pub fn file_system(plugin: &PluginId, payload: &Value) -> Result<FileSystemDef> {
    let invalid = |reason: String| {
        Error::new("plugin.contribution.invalid")
            .with("plugin", plugin.as_str())
            .with("contribution", FILE_SYSTEM_POINT)
            .with("reason", reason)
    };
    let parsed: Payload =
        serde_json::from_value(payload.clone()).map_err(|e| invalid(e.to_string()))?;
    Scheme::parse(&parsed.scheme)
        .map_err(|_| invalid(format!("bad scheme {:?}", parsed.scheme)))?;
    if RESERVED.contains(&parsed.scheme.as_str()) {
        return Err(invalid(format!("scheme {:?} is the core's", parsed.scheme)));
    }
    if parsed.implementation.trim().is_empty() {
        return Err(invalid("no impl".into()));
    }
    if let Some(extension) = &parsed.extension
        && (extension.is_empty() || !extension.chars().all(|c| c.is_ascii_alphanumeric()))
    {
        return Err(invalid(format!("bad extension {extension:?}")));
    }
    Ok(FileSystemDef {
        plugin: plugin.clone(),
        scheme: parsed.scheme,
        implementation: parsed.implementation,
        opens: parsed.opens,
        extension: parsed.extension,
    })
}

/// The file systems plugins contribute, served through the documents' VFS.
pub struct FileSystems {
    vfs: Arc<Vfs>,
    defs: Mutex<Vec<FileSystemDef>>,
    caller: Arc<OnceLock<Caller>>,
}

impl std::fmt::Debug for FileSystems {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileSystems")
            .field("defs", &self.defs)
            .finish_non_exhaustive()
    }
}

impl Default for FileSystems {
    /// Served through a VFS of their own.
    fn default() -> Self {
        Self::new(Arc::new(Vfs::new()))
    }
}

impl FileSystems {
    /// File systems served through `vfs`.
    pub fn new(vfs: Arc<Vfs>) -> Self {
        Self {
            vfs,
            defs: Mutex::default(),
            caller: Arc::default(),
        }
    }

    /// How the plugins' code is called.
    pub fn set_caller(
        &self,
        caller: impl Fn(&PluginId, &str, &str, &Value, Duration) -> Result<Value>
        + Send
        + Sync
        + 'static,
    ) {
        let _ = self.caller.set(Arc::new(caller));
    }

    /// Serves `def`'s scheme, unless another plugin serves it already.
    pub fn add(&self, def: FileSystemDef) -> Result<()> {
        let mut defs = lock(&self.defs);
        if let Some(taken) = defs.iter().find(|d| d.scheme == def.scheme) {
            if *taken == def {
                return Ok(());
            }
            return Err(Error::new("vfs.scheme.taken")
                .with("scheme", def.scheme.as_str())
                .with("plugin", taken.plugin.as_str()));
        }
        self.vfs.register(Arc::new(PluginFileSystem {
            def: def.clone(),
            caller: Arc::clone(&self.caller),
        }));
        defs.push(def);
        Ok(())
    }

    /// Stops serving the schemes of `plugin`.
    pub fn remove_plugin(&self, plugin: &PluginId) {
        let mut defs = lock(&self.defs);
        for def in defs.iter().filter(|d| d.plugin == *plugin) {
            self.vfs.unregister(&def.scheme);
        }
        defs.retain(|d| d.plugin != *plugin);
    }

    /// The file of a contributed scheme that `path` opens as, when its name matches the
    /// scheme's `opens`: `<scheme>:///<path's scheme><path's path>`, its extension replaced.
    pub fn opened_as(&self, path: &VfsPath) -> Option<VfsPath> {
        let name = path.file_name()?;
        let defs = lock(&self.defs);
        let def = defs.iter().find(|d| {
            d.scheme != path.scheme().as_str()
                && d.opens.iter().any(|glob| glob_matches(glob, name))
        })?;
        let mut inner = format!("/{}{}", path.scheme().as_str(), path.path());
        if let Some(extension) = &def.extension
            && let Some(dot) = inner
                .rfind('.')
                .filter(|dot| *dot > inner.rfind('/').unwrap_or(0))
        {
            inner.truncate(dot + 1);
            inner.push_str(extension);
        }
        VfsPath::new(Scheme::parse(&def.scheme).ok()?, &inner).ok()
    }
}

/// One contributed scheme, read through its plugin's code.
struct PluginFileSystem {
    def: FileSystemDef,
    caller: Arc<OnceLock<Caller>>,
}

impl std::fmt::Debug for PluginFileSystem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PluginFileSystem")
            .field("def", &self.def)
            .finish_non_exhaustive()
    }
}

impl FileSystemProvider for PluginFileSystem {
    fn scheme(&self) -> &str {
        &self.def.scheme
    }

    fn metadata(&self, _path: &VfsPath) -> Result<Metadata> {
        Ok(Metadata {
            kind: FileKind::File,
            len: 0,
            modified_ms: None,
            readonly: true,
            symlink: false,
        })
    }

    fn read(&self, path: &VfsPath) -> Result<Vec<u8>> {
        let caller = self.caller.get().ok_or_else(|| {
            Error::new("vfs.unavailable").with("scheme", self.def.scheme.as_str())
        })?;
        let answer = caller(
            &self.def.plugin,
            &self.def.implementation,
            READ,
            &json!({ "path": path.to_string() }),
            READ_TIMEOUT,
        )?;
        let text = answer["text"].as_str().ok_or_else(|| {
            Error::new("plugin.result.invalid")
                .with("reason", "no text in the file system's answer")
        })?;
        Ok(text.as_bytes().to_vec())
    }

    fn read_dir(&self, path: &VfsPath) -> Result<Vec<DirEntry>> {
        Err(Error::new("vfs.not-a-directory").with("path", path.to_string()))
    }
}

#[cfg(test)]
#[path = "file_systems_test.rs"]
mod tests;
