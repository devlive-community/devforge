//! What to start for a process plugin and with which environment.

use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use devforge_base::{Error, PluginId, Result, programs};
use devforge_plugin_manifest::{Manifest, Runtime};

/// Version of the host–plugin protocol sent in `initialize`.
pub const PROTOCOL_VERSION: &str = "1.0";

/// Target triple of this build, substituted for `{target}` in entries.
pub const TARGET_TRIPLE: &str = if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
    "aarch64-apple-darwin"
} else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
    "x86_64-apple-darwin"
} else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
    "aarch64-unknown-linux-gnu"
} else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
    "x86_64-unknown-linux-gnu"
} else if cfg!(all(target_os = "windows", target_arch = "aarch64")) {
    "aarch64-pc-windows-msvc"
} else if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
    "x86_64-pc-windows-msvc"
} else {
    "unknown"
};

/// Variables passed through from the IDE's environment; everything else is dropped so
/// plugins do not see tokens or credentials the IDE was started with.
const PASSED_THROUGH: &[&str] = &[
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "TZ",
    "TMPDIR",
    "TMP",
    "TEMP",
    "SystemRoot",
    "SYSTEMROOT",
    "windir",
    "USERPROFILE",
    "APPDATA",
    "LOCALAPPDATA",
    "ProgramData",
    // Where Homebrew is, when it is not in its usual folder.
    "HOMEBREW_PREFIX",
];

/// Everything needed to start one process plugin.
#[derive(Debug, Clone)]
pub struct LaunchSpec {
    pub plugin: PluginId,
    pub program: PathBuf,
    pub args: Vec<String>,
    /// Working directory; the plugin's install directory by default.
    pub cwd: PathBuf,
    /// Added after the passed-through variables.
    pub env: Vec<(String, String)>,
    /// Exposed as `DEVFORGE_PLUGIN_DATA` when set.
    pub data_dir: Option<PathBuf>,
    /// Exposed as `DEVFORGE_PLUGIN_CACHE` when set: what the plugin can make again.
    pub cache_dir: Option<PathBuf>,
    /// Time limit of `initialize` and of calls that do not name their own.
    pub timeout: Duration,
    /// Time the process gets to exit after `shutdown` before it is killed.
    pub grace: Duration,
}

impl LaunchSpec {
    pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);
    pub const DEFAULT_GRACE: Duration = Duration::from_secs(5);

    pub fn new(plugin: PluginId, program: PathBuf, cwd: PathBuf) -> Self {
        Self {
            plugin,
            program,
            args: Vec::new(),
            cwd,
            env: Vec::new(),
            data_dir: None,
            cache_dir: None,
            timeout: Self::DEFAULT_TIMEOUT,
            grace: Self::DEFAULT_GRACE,
        }
    }

    /// The launch of an installed process plugin: `entry` resolved inside `install_dir`.
    pub fn from_manifest(manifest: &Manifest, install_dir: &Path) -> Result<Self> {
        let info = &manifest.plugin;
        if info.runtime != Some(Runtime::Process) {
            return Err(Error::new("process.runtime.mismatch").with("plugin", info.id.as_str()));
        }
        let entry = info
            .entry
            .as_deref()
            .ok_or_else(|| Error::new("manifest.entry.missing"))?;
        let program = resolve_entry(install_dir, entry)?;
        if !program.is_file() {
            return Err(Error::new("process.entry.missing")
                .with("plugin", info.id.as_str())
                .with("path", program.display().to_string()));
        }
        Ok(Self::new(
            info.id.clone(),
            program,
            install_dir.to_path_buf(),
        ))
    }

    /// The environment the process starts with.
    pub fn environment(&self) -> Vec<(OsString, OsString)> {
        let mut env: Vec<(OsString, OsString)> = PASSED_THROUGH
            .iter()
            .filter_map(|name| {
                let value = if *name == "PATH" {
                    programs::search_path().map(OsString::from)
                } else {
                    std::env::var_os(name)
                };
                value.map(|value| ((*name).into(), value))
            })
            .collect();
        env.push(("DEVFORGE_PLUGIN_ID".into(), self.plugin.as_str().into()));
        env.push(("DEVFORGE_PLUGIN_DIR".into(), self.cwd.clone().into()));
        if let Some(data) = &self.data_dir {
            env.push(("DEVFORGE_PLUGIN_DATA".into(), data.clone().into()));
        }
        if let Some(cache) = &self.cache_dir {
            env.push(("DEVFORGE_PLUGIN_CACHE".into(), cache.clone().into()));
        }
        env.extend(
            self.env
                .iter()
                .map(|(name, value)| (name.into(), value.into())),
        );
        env
    }
}

/// Substitutes `{target}` and `{exe}` and keeps the result inside `install_dir`.
pub fn resolve_entry(install_dir: &Path, entry: &str) -> Result<PathBuf> {
    let exe = std::env::consts::EXE_SUFFIX;
    let relative = entry
        .replace("{target}", TARGET_TRIPLE)
        .replace("{exe}", exe);
    let path = Path::new(&relative);
    let inside = !relative.is_empty()
        && path
            .components()
            .all(|component| matches!(component, Component::Normal(_)));
    if !inside {
        return Err(Error::new("process.entry.invalid").with("entry", entry));
    }
    Ok(install_dir.join(path))
}

#[cfg(test)]
#[path = "launch_test.rs"]
mod tests;
