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
//!
//! A file system may be another view of one (`views = "decompiled"`, with a `title` such as
//! "Bytecode"): the same file shown otherwise. A document of either lists them all (see
//! [`FileSystems::views_of`]), so the editor switches between them; a view's file has the
//! same path after the scheme, its extension being the view's.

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
    /// What the editor calls its files among the views of one (translation key).
    pub title: Option<String>,
    /// The scheme whose files it shows otherwise.
    pub views: Option<String>,
}

/// One way to show a file, as a document lists them.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub plugin: PluginId,
    /// Translation key of the plugin.
    pub title: String,
    pub path: String,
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
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    views: Option<String>,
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
    if let Some(base) = &parsed.views
        && (Scheme::parse(base).is_err() || *base == parsed.scheme)
    {
        return Err(invalid(format!("bad views {base:?}")));
    }
    if parsed.views.is_some() && parsed.title.is_none() {
        return Err(invalid("a view needs a title".into()));
    }
    Ok(FileSystemDef {
        plugin: plugin.clone(),
        scheme: parsed.scheme,
        implementation: parsed.implementation,
        opens: parsed.opens,
        extension: parsed.extension,
        title: parsed.title,
        views: parsed.views,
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

    /// What the files are read through.
    pub fn vfs(&self) -> &Vfs {
        &self.vfs
    }

    /// The plugin serving `scheme`, if one does.
    pub fn owner(&self, scheme: &str) -> Option<PluginId> {
        lock(&self.defs)
            .iter()
            .find(|d| d.scheme == scheme)
            .map(|d| d.plugin.clone())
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
        if let Some(extension) = &def.extension {
            swap_extension(&mut inner, extension);
        }
        VfsPath::new(Scheme::parse(&def.scheme).ok()?, &inner).ok()
    }
}

impl FileSystems {
    /// The ways to show the file at `path` when its scheme is one of several views of the
    /// same files (the scheme viewed and those viewing it, each with a title); none otherwise.
    pub fn views_of(&self, path: &VfsPath) -> Vec<View> {
        let defs = lock(&self.defs);
        let scheme = path.scheme().as_str();
        let Some(own) = defs.iter().find(|d| d.scheme == scheme) else {
            return Vec::new();
        };
        let base = own.views.as_deref().unwrap_or(scheme);
        let group: Vec<&FileSystemDef> = defs
            .iter()
            .filter(|d| d.scheme == base || d.views.as_deref() == Some(base))
            .filter(|d| d.title.is_some())
            .collect();
        if group.len() < 2 {
            return Vec::new();
        }
        group
            .into_iter()
            .filter_map(|def| {
                let mut inner = path.path().to_string();
                if let Some(extension) = &def.extension {
                    swap_extension(&mut inner, extension);
                }
                let path = VfsPath::new(Scheme::parse(&def.scheme).ok()?, &inner).ok()?;
                Some(View {
                    plugin: def.plugin.clone(),
                    title: def.title.clone()?,
                    path: path.to_string(),
                })
            })
            .collect()
    }
}

/// Replaces the extension of the file `path` names with `extension`, if it has one.
fn swap_extension(path: &mut String, extension: &str) {
    if let Some(dot) = path
        .rfind('.')
        .filter(|dot| *dot > path.rfind('/').unwrap_or(0))
    {
        path.truncate(dot + 1);
        path.push_str(extension);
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
