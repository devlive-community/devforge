//! How Eclipse JDT LS is started: on the JVM Bridge's Java runtime, from the unpacked
//! resource, with a writable configuration and a workspace of its own for each project in the
//! plugin's data folder (it keeps its indexes and build state there, never in the project).

use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use serde_json::{Value, json};

/// The method of the plugin's code the IDE asks how to start the server.
pub const LAUNCH: &str = "launch";

/// The Java version the server needs at least.
pub const JAVA_NEEDED: u32 = 25;

/// The launcher jar's name starts with this and has the version after it.
const LAUNCHER: &str = "org.eclipse.equinox.launcher_";

/// The configuration folder of the unpacked server for this machine.
pub fn config_name() -> Option<&'static str> {
    let arm = std::env::consts::ARCH == "aarch64";
    match (std::env::consts::OS, arm) {
        ("macos", false) => Some("config_mac"),
        ("macos", true) => Some("config_mac_arm"),
        ("linux", false) => Some("config_linux"),
        ("linux", true) => Some("config_linux_arm"),
        ("windows", false) => Some("config_win"),
        _ => None,
    }
}

/// The launcher jar in the unpacked server `dir`.
pub fn launcher(dir: &Path) -> Result<PathBuf> {
    let missing = || Error::new("jdt.server-broken").with("dir", dir.display().to_string());
    let plugins = dir.join("plugins");
    let mut found: Vec<PathBuf> = std::fs::read_dir(&plugins)
        .map_err(|_| missing())?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with(LAUNCHER) && n.ends_with(".jar"))
        })
        .collect();
    found.sort();
    found.pop().ok_or_else(missing)
}

/// Checks that a runtime of Java `version` (`25.0.5.1+2`) runs the server: otherwise it would
/// stop at once, unable to load its own modules.
pub fn check_runtime(version: &str) -> Result<()> {
    let feature = version
        .split(|c: char| !c.is_ascii_digit())
        .next()
        .and_then(|major| major.parse::<u32>().ok());
    match feature {
        Some(feature) if feature >= JAVA_NEEDED => Ok(()),
        _ => Err(Error::new("jdt.runtime-too-old")
            .with("version", version)
            .with("needed", JAVA_NEEDED.to_string())),
    }
}

/// FNV-1a of `text`, naming a project's workspace.
/// Changed when what the server imports changes, so that each project's workspace is made
/// anew rather than kept with projects it should no longer hold.
const WORKSPACE_LAYOUT: &str = "\0imports-2";

fn fnv(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// A jar another plugin has the server load (an OSGi bundle extending it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bundle {
    /// The contributing plugin.
    pub plugin: String,
    /// Its resource holding the jar.
    pub resource: String,
    pub path: PathBuf,
}

/// What the server needs, once prepared.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prepared {
    /// The unpacked server.
    pub server: PathBuf,
    /// Its version, which names its configuration.
    pub version: String,
    pub java: PathBuf,
    /// The bundles of other plugins it loads.
    pub bundles: Vec<Bundle>,
}

/// The answer to `launch` for the project at `root`: the command, its arguments and the
/// settings (`settings`), with the plugin's data folder `data` and its cache folder `cache`,
/// where the projects' workspaces go (in `data` without one).
pub fn launch(
    prepared: &Prepared,
    data: &Path,
    cache: Option<&Path>,
    root: &Path,
    settings: &Value,
) -> Result<Value> {
    let config = config_name().ok_or_else(|| {
        Error::new("jdt.platform-unsupported")
            .with("os", std::env::consts::OS)
            .with("arch", std::env::consts::ARCH)
    })?;
    let launcher = launcher(&prepared.server)?;
    let shared = prepared.server.join(config);
    let configuration = data.join("config").join(&prepared.version);
    let name = root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let name: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .take(32)
        .collect();
    let workspaces = cache.unwrap_or(data).join("workspaces");
    // Workspaces are made again from the project: those kept in the data folder before they
    // moved to the cache folder go.
    let moved = data.join("workspaces");
    if cache.is_some() && moved.is_dir() {
        let _ = std::fs::remove_dir_all(&moved);
    }
    let workspace = workspaces.join(format!(
        "{name}-{:016x}",
        fnv(&format!("{}{WORKSPACE_LAYOUT}", root.display()))
    ));
    // A workspace from before hidden folders were left out may hold a copy of the project
    // imported in place of it: it is made anew.
    let older = workspaces.join(format!("{name}-{:016x}", fnv(&root.display().to_string())));
    if older.is_dir() && !workspace.exists() {
        let _ = std::fs::remove_dir_all(&older);
    }
    let path = |p: &Path| p.display().to_string();
    let args = vec![
        "-Declipse.application=org.eclipse.jdt.ls.core.id1".to_string(),
        "-Dosgi.bundles.defaultStartLevel=4".to_string(),
        "-Declipse.product=org.eclipse.jdt.ls.core.product".to_string(),
        // `.project`, `.classpath` and `.settings` go to the workspace, not into the project.
        "-Djava.import.generatesMetadataFilesAtProjectRoot=false".to_string(),
        // The unpacked server stays as downloaded: its configuration is read from there,
        // what the server writes goes to the plugin's data folder.
        "-Dosgi.checkConfiguration=true".to_string(),
        format!("-Dosgi.sharedConfiguration.area={}", path(&shared)),
        "-Dosgi.sharedConfiguration.area.readOnly=true".to_string(),
        "-Dosgi.configuration.cascaded=true".to_string(),
        "-Xms64m".to_string(),
        "-Xmx2G".to_string(),
        "-XX:+UseParallelGC".to_string(),
        "-XX:GCTimeRatio=4".to_string(),
        "-XX:AdaptiveSizePolicyWeight=90".to_string(),
        "-Dsun.zip.disableMemoryMapping=true".to_string(),
        "-Dfile.encoding=UTF-8".to_string(),
        "--add-modules=ALL-SYSTEM".to_string(),
        "--add-opens".to_string(),
        "java.base/java.util=ALL-UNNAMED".to_string(),
        "--add-opens".to_string(),
        "java.base/java.lang=ALL-UNNAMED".to_string(),
        "-jar".to_string(),
        path(&launcher),
        "-configuration".to_string(),
        path(&configuration),
        "-data".to_string(),
        path(&workspace),
    ];
    Ok(json!({
        "command": prepared.java,
        "args": args,
        "cwd": root,
        "initializationOptions": {
            "bundles": prepared.bundles.iter().map(|b| path(&b.path)).collect::<Vec<_>>(),
            "settings": settings,
            "extendedClientCapabilities": {
                "classFileContentsSupport": true,
                "progressReportProvider": false,
            },
        },
        "settings": settings,
    }))
}

#[cfg(test)]
#[path = "launch_test.rs"]
mod tests;
