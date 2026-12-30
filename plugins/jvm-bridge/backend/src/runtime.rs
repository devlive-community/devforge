//! The Java runtime the sidecar runs on, kept in the plugin's data folder apart from the JDKs
//! the user's projects build with (it never shows among them).
//!
//! The data folder holds `runtime/<release>/` (the unpacked runtime; on macOS its home is
//! `Contents/Home` inside) and `runtime/current.json`, the [`Runtime`] in use. Provisioning
//! (see [`provision`]) finds the release to use, downloads it (checksum checked by the IDE)
//! into `downloads/`, unpacks it into a hidden folder under `runtime/`, checks that its `java`
//! starts and is of [`FEATURE`], moves it in place, records it and removes the runtimes it
//! replaces and the archive. A failed or cancelled run leaves the runtime in use as it was.
//!
//! Errors: `bridge.runtime-invalid` (`dir`), `bridge.runtime-broken` (`reason`), `bridge.io`
//! (`path`, `reason`), those of unpacking ([`crate::archive`]), of the catalog
//! ([`crate::adoptium`]) and of downloading.

use std::fs;
use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use serde::{Deserialize, Serialize};

use crate::adoptium::{FEATURE, Release};
use devforge_fetched::archive::{self, Format, io_error};

/// The runtime in use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Runtime {
    /// The release it came from: `jdk-25.0.2.1+4`.
    pub name: String,
    /// `25.0.2.1+4`.
    pub version: String,
    pub home: PathBuf,
    pub java: PathBuf,
}

/// The launcher's file name.
pub const JAVA: &str = if cfg!(windows) { "java.exe" } else { "java" };

/// What provisioning asks of the world; the plugin's goes through the IDE.
pub trait Steps {
    /// Shows the step it is at (a text key).
    fn step(&self, step: &str);
    /// The release to install.
    fn release(&self) -> Result<Release>;
    /// Downloads `release` to `path` (relative to the data folder), checksum checked; answers
    /// where it is.
    fn download(&self, release: &Release, path: &str) -> Result<PathBuf>;
    /// Whether the user cancelled.
    fn cancelled(&self) -> bool;
    /// Fails unless `java` starts.
    fn check(&self, java: &Path) -> Result<()>;
}

/// Whether the runtime at `home` is a JDK. Told by its compiler: the `release` file of a JRE may
/// list the modules of the JDK it was made from.
pub fn is_jdk(home: &Path) -> bool {
    let javac = if cfg!(windows) { "javac.exe" } else { "javac" };
    home.join("bin").join(javac).is_file()
}

fn runtimes(data: &Path) -> PathBuf {
    data.join("runtime")
}

fn current_file(data: &Path) -> PathBuf {
    runtimes(data).join("current.json")
}

/// The runtime in use, if it is still there; not a JRE an earlier version downloaded.
pub fn installed(data: &Path) -> Option<Runtime> {
    let text = fs::read_to_string(current_file(data)).ok()?;
    let runtime: Runtime = serde_json::from_str(&text).ok()?;
    let inside = runtime.home.starts_with(runtimes(data));
    (inside
        && runtime.java.is_file()
        && is_jdk(&runtime.home)
        && feature_of(&runtime.version) == Some(FEATURE))
    .then_some(runtime)
}

/// The Java version `version` starts with: `25.0.2.1+4` → 25.
fn feature_of(version: &str) -> Option<u32> {
    let end = version
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(version.len());
    version[..end].parse().ok()
}

/// The runtime's home in `dir`: `dir` itself, its one subfolder, or that subfolder's
/// `Contents/Home` (a macOS bundle).
pub fn find_home(dir: &Path) -> Result<PathBuf> {
    let has_java = |home: &Path| home.join("bin").join(JAVA).is_file();
    let mut candidates = vec![dir.to_path_buf(), dir.join("Contents/Home")];
    let subfolders: Vec<PathBuf> = fs::read_dir(dir)
        .map_err(|e| io_error(dir, &e))?
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| path.is_dir())
        .collect();
    if let [only] = subfolders.as_slice() {
        candidates.push(only.clone());
        candidates.push(only.join("Contents/Home"));
    }
    candidates
        .into_iter()
        .find(|home| has_java(home))
        .ok_or_else(|| Error::new("bridge.runtime-invalid").with("dir", dir.display().to_string()))
}

/// The `JAVA_RUNTIME_VERSION` (else `JAVA_VERSION`) of the home's `release` file.
pub fn release_version(home: &Path) -> Option<String> {
    let text = fs::read_to_string(home.join("release")).ok()?;
    let value = |key: &str| {
        text.lines().find_map(|line| {
            let (name, value) = line.split_once('=')?;
            (name.trim() == key).then(|| value.trim().trim_matches('"').to_string())
        })
    };
    value("JAVA_RUNTIME_VERSION").or_else(|| value("JAVA_VERSION"))
}

/// A folder name for release `name`: `jdk-25.0.2.1+4` → `jdk-25.0.2.1-4-jdk`.
pub fn folder_name(name: &str) -> String {
    let safe: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '-'
            }
        })
        .collect();
    format!("{}-jdk", safe.trim_start_matches('.'))
}

fn write_current(data: &Path, runtime: &Runtime) -> Result<()> {
    let path = current_file(data);
    let staged = path.with_extension("json.tmp");
    let text = serde_json::to_string_pretty(runtime).map_err(|e| {
        Error::new("bridge.io")
            .with("path", path.display().to_string())
            .with("reason", e.to_string())
    })?;
    fs::write(&staged, text).map_err(|e| io_error(&staged, &e))?;
    fs::rename(&staged, &path).map_err(|e| io_error(&path, &e))
}

/// Removes every runtime folder but `keep`; what cannot be removed now is left for next time.
fn prune(data: &Path, keep: &Path) {
    let Ok(entries) = fs::read_dir(runtimes(data)) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let hidden = entry.file_name().to_string_lossy().starts_with('.');
        if path.is_dir() && path != keep && !hidden {
            let _ = fs::remove_dir_all(&path);
        }
    }
}

/// Installs the runtime `steps` finds into `data` and makes it the one in use.
pub fn provision(steps: &dyn Steps, data: &Path) -> Result<Runtime> {
    steps.step("task.runtime.resolve");
    let release = steps.release()?;
    let root = runtimes(data);
    fs::create_dir_all(&root).map_err(|e| io_error(&root, &e))?;
    let folder = root.join(folder_name(&release.name));
    if let Ok(home) = find_home(&folder) {
        // Already unpacked by an earlier run that did not finish recording it.
        if is_jdk(&home) && steps.check(&home.join("bin").join(JAVA)).is_ok() {
            return finish(data, &release, &folder, &home, None);
        }
    }

    steps.step("task.runtime.download");
    let archive = steps.download(&release, &format!("downloads/{}", release.filename))?;
    if steps.cancelled() {
        return Err(Error::new("task.cancelled"));
    }

    steps.step("task.runtime.unpack");
    let staging = root.join(format!(".unpacking-{}", std::process::id()));
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(&staging).map_err(|e| io_error(&staging, &e))?;
    let outcome = unpack_and_check(steps, &release, &archive, &staging, &folder);
    let _ = fs::remove_dir_all(&staging);
    let home = match outcome {
        Ok(home) => home,
        Err(error) => {
            let _ = fs::remove_file(&archive);
            return Err(error);
        }
    };
    finish(data, &release, &folder, &home, Some(&archive))
}

/// Unpacks `archive` into `staging`, checks the runtime and moves it to `folder`; answers its
/// home there.
fn unpack_and_check(
    steps: &dyn Steps,
    release: &Release,
    archive: &Path,
    staging: &Path,
    folder: &Path,
) -> Result<PathBuf> {
    archive::unpack(archive, Format::of(&release.filename)?, staging, &|| {
        steps.cancelled()
    })?;
    let top = only_folder(staging)?;
    let home = find_home(&top)?;
    steps.step("task.runtime.verify");
    let version = release_version(&home).unwrap_or_default();
    if feature_of(&version) != Some(FEATURE) {
        return Err(Error::new("bridge.runtime-broken")
            .with("reason", format!("release {version}, not Java {FEATURE}")));
    }
    if !is_jdk(&home) {
        return Err(Error::new("bridge.runtime-broken").with("reason", "a JRE, not a JDK"));
    }
    steps.check(&home.join("bin").join(JAVA))?;
    let inner = home
        .strip_prefix(&top)
        .unwrap_or(Path::new(""))
        .to_path_buf();
    if folder.exists() {
        fs::remove_dir_all(folder).map_err(|e| io_error(folder, &e))?;
    }
    fs::rename(&top, folder).map_err(|e| io_error(folder, &e))?;
    Ok(folder.join(inner))
}

/// The one folder an archive unpacked to.
fn only_folder(dir: &Path) -> Result<PathBuf> {
    let entries: Vec<PathBuf> = fs::read_dir(dir)
        .map_err(|e| io_error(dir, &e))?
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .collect();
    match entries.as_slice() {
        [only] if only.is_dir() => Ok(only.clone()),
        _ => Err(Error::new("bridge.runtime-invalid").with("dir", dir.display().to_string())),
    }
}

fn finish(
    data: &Path,
    release: &Release,
    folder: &Path,
    home: &Path,
    archive: Option<&Path>,
) -> Result<Runtime> {
    let version = release_version(home).unwrap_or_else(|| release.version.clone());
    let runtime = Runtime {
        name: release.name.clone(),
        version,
        home: home.to_path_buf(),
        java: home.join("bin").join(JAVA),
    };
    write_current(data, &runtime)?;
    prune(data, folder);
    if let Some(archive) = archive {
        let _ = fs::remove_file(archive);
    }
    Ok(runtime)
}

/// Fails unless `java -version` runs and exits cleanly.
pub fn run_java(java: &Path) -> Result<()> {
    let broken = |reason: String| Error::new("bridge.runtime-broken").with("reason", reason);
    let output = std::process::Command::new(java)
        .arg("-version")
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| broken(e.to_string()))?;
    if output.status.success() {
        Ok(())
    } else {
        let text = String::from_utf8_lossy(&output.stderr);
        Err(broken(text.lines().next().unwrap_or_default().to_string()))
    }
}

#[cfg(test)]
#[path = "runtime_test.rs"]
mod tests;
