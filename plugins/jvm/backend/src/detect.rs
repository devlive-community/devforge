//! Finding the JDKs installed on this machine: `JAVA_HOME`, `PATH`, the system's usual folders,
//! version managers (SDKMAN, jenv, asdf, mise, jabba, Homebrew, Scoop) and other tools'
//! download folders (`~/.jdks`, Gradle's toolchains, DevForge's own).
//!
//! A folder is a JDK when it has a `release` file and `bin/javac`; a JRE alone is left out.
//! Each JDK is reported once, under the first place it was found.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::release;

/// A JDK found on the machine, in the shape the toolchains plugin registers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FoundJdk {
    pub kind: &'static str,
    pub vendor: Option<String>,
    pub version: String,
    pub arch: String,
    pub home: PathBuf,
    pub source: Source,
    pub features: Vec<String>,
    pub executables: BTreeMap<String, PathBuf>,
}

/// Where it was found, as the toolchains plugin records it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Source {
    Detected { how: String },
}

/// What the search looks at: the environment, the user's home and the system's folders.
#[derive(Debug, Clone, Default)]
pub struct Places {
    pub env: BTreeMap<String, String>,
    pub home: Option<PathBuf>,
    /// Folders whose subfolders may be JDKs, with the name of the place.
    pub system: Vec<(String, PathBuf)>,
}

impl Places {
    /// This machine's.
    pub fn current() -> Self {
        let env: BTreeMap<String, String> = std::env::vars().collect();
        let home = env
            .get("HOME")
            .or_else(|| env.get("USERPROFILE"))
            .map(PathBuf::from);
        let mut system = Vec::new();
        let mut add = |name: &str, path: PathBuf| system.push((name.to_string(), path));
        if cfg!(target_os = "macos") {
            add("system", "/Library/Java/JavaVirtualMachines".into());
            if let Some(home) = &home {
                add("system", home.join("Library/Java/JavaVirtualMachines"));
            }
            add("homebrew", "/opt/homebrew/opt".into());
            add("homebrew", "/usr/local/opt".into());
        } else if cfg!(windows) {
            for key in ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"] {
                if let Some(root) = env.get(key) {
                    // Vendors install under <Program Files>/<vendor>/<jdk>.
                    let root = PathBuf::from(root);
                    for vendor in subfolders(&root) {
                        add("system", vendor);
                    }
                }
            }
        } else {
            add("system", "/usr/lib/jvm".into());
            add("system", "/usr/java".into());
            add("system", "/usr/local/java".into());
            add("system", "/opt".into());
            add("system", "/opt/java".into());
            add("homebrew", "/home/linuxbrew/.linuxbrew/opt".into());
        }
        Self { env, home, system }
    }

    pub fn var(&self, name: &str) -> Option<PathBuf> {
        self.env
            .get(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    }

    /// Folders whose subfolders may be JDKs, in the order they are searched: the system's
    /// first, as version managers such as jenv link to those.
    fn containers(&self) -> Vec<(String, PathBuf)> {
        let mut out = self.system.clone();
        let home = self.home.as_deref();
        let at = |var: &str, default: Option<PathBuf>| self.var(var).or(default);
        let mut add = |name: &str, path: Option<PathBuf>| {
            if let Some(path) = path {
                out.push((name.to_string(), path));
            }
        };
        add(
            "sdkman",
            at("SDKMAN_DIR", home.map(|h| h.join(".sdkman"))).map(|d| d.join("candidates/java")),
        );
        add("jenv", home.map(|h| h.join(".jenv/versions")));
        add(
            "asdf",
            at("ASDF_DATA_DIR", home.map(|h| h.join(".asdf"))).map(|d| d.join("installs/java")),
        );
        add(
            "mise",
            at("MISE_DATA_DIR", home.map(|h| h.join(".local/share/mise")))
                .map(|d| d.join("installs/java")),
        );
        add("jabba", home.map(|h| h.join(".jabba/jdk")));
        add(
            "scoop",
            at("SCOOP", home.map(|h| h.join("scoop"))).map(|d| d.join("apps")),
        );
        add("jdks", home.map(|h| h.join(".jdks")));
        add("gradle", home.map(|h| h.join(".gradle/jdks")));
        add("devforge", home.map(|h| h.join(".devforge/toolchains/jdk")));
        out
    }
}

/// The immediate subfolders of `dir`, by name; none when it cannot be read.
fn subfolders(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut folders: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| path.is_dir())
        .collect();
    folders.sort();
    folders
}

/// The JDK homes `dir` holds: itself, its macOS bundle's `Contents/Home`, Homebrew's
/// `libexec` layout, or, for folders that wrap one more level (Gradle, Scoop), those of its
/// subfolders.
fn jdk_homes(dir: &Path) -> Vec<PathBuf> {
    let direct = |dir: &Path| {
        [
            dir.to_path_buf(),
            dir.join("Contents/Home"),
            dir.join("libexec/openjdk.jdk/Contents/Home"),
            dir.join("libexec"),
        ]
        .into_iter()
        .find(|home| is_jdk(home))
    };
    match direct(dir) {
        Some(home) => vec![home],
        None => subfolders(dir)
            .into_iter()
            .filter_map(|sub| direct(&sub))
            .collect(),
    }
}

fn javac(home: &Path) -> PathBuf {
    home.join("bin")
        .join(format!("javac{}", std::env::consts::EXE_SUFFIX))
}

fn is_jdk(home: &Path) -> bool {
    home.join("release").is_file() && javac(home).is_file()
}

/// What the JDK at `home` says about itself; `None` when its `release` file names no version.
pub fn describe(home: &Path, how: &str) -> Option<FoundJdk> {
    let text = std::fs::read_to_string(home.join("release")).ok()?;
    let facts = release::parse(&text);
    let version = facts
        .get("JAVA_RUNTIME_VERSION")
        .and_then(|v| release::normalize_version(v))
        .or_else(|| {
            facts
                .get("JAVA_VERSION")
                .and_then(|v| release::normalize_version(v))
        })?;
    let arch = facts
        .get("OS_ARCH")
        .map(|arch| arch_name(arch))
        .unwrap_or_else(|| arch_name(std::env::consts::ARCH));
    let exe = std::env::consts::EXE_SUFFIX;
    let executables = ["java", "javac", "jar", "jshell", "javadoc"]
        .into_iter()
        .filter_map(|name| {
            let path = home.join("bin").join(format!("{name}{exe}"));
            path.is_file().then(|| (name.to_string(), path))
        })
        .collect();
    Some(FoundJdk {
        kind: "jdk",
        vendor: release::vendor(&facts),
        version,
        arch,
        home: home.to_path_buf(),
        source: Source::Detected {
            how: how.to_string(),
        },
        features: release::features(&facts, home),
        executables,
    })
}

/// The one JDK unpacked in `dir` (at its top, or in `Contents/Home` and the like), once it is
/// seen to run: `bin/java -version` must succeed.
///
/// Errors: `jdk.not-found` (`dir`), `jdk.ambiguous` (`dir`), `jdk.release-invalid` (`home`),
/// `jdk.broken` (`home`, `reason`).
pub fn verify(dir: &Path) -> devforge_base::Result<FoundJdk> {
    use devforge_base::Error;
    let shown = || dir.display().to_string();
    let home = match jdk_homes(dir).as_slice() {
        [] => return Err(Error::new("jdk.not-found").with("dir", shown())),
        [home] => home.clone(),
        _ => return Err(Error::new("jdk.ambiguous").with("dir", shown())),
    };
    let jdk = describe(&home, "download").ok_or_else(|| {
        Error::new("jdk.release-invalid").with("home", home.display().to_string())
    })?;
    let java = home
        .join("bin")
        .join(format!("java{}", std::env::consts::EXE_SUFFIX));
    let broken = |reason: String| {
        Error::new("jdk.broken")
            .with("home", home.display().to_string())
            .with("reason", reason)
    };
    let output = std::process::Command::new(&java)
        .arg("-version")
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|error| broken(error.to_string()))?;
    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stderr);
        return Err(broken(said.lines().next().unwrap_or_default().to_string()));
    }
    Ok(jdk)
}

/// The toolchains plugin's name for an architecture.
fn arch_name(arch: &str) -> String {
    match arch.to_ascii_lowercase().as_str() {
        "x86_64" | "amd64" | "x64" => "x64",
        "aarch64" | "arm64" => "aarch64",
        "x86" | "i386" | "i586" | "i686" => "x86",
        "arm" | "arm32" | "armv7" => "arm32",
        other => return other.to_string(),
    }
    .to_string()
}

/// Every JDK found in `places`.
pub fn detect(places: &Places) -> Vec<FoundJdk> {
    let mut seen: BTreeSet<PathBuf> = BTreeSet::new();
    let mut found = Vec::new();
    let mut consider = |home: PathBuf, how: &str| {
        // The same JDK through a link (a version manager's `current`, jenv) counts once.
        // Recorded where it really is, so the folder stays right when the link moves on.
        let home = std::fs::canonicalize(&home).unwrap_or(home);
        if seen.insert(home.clone())
            && let Some(jdk) = describe(&home, how)
        {
            found.push(jdk);
        }
    };
    if let Some(java_home) = places.var("JAVA_HOME") {
        for home in jdk_homes(&java_home) {
            consider(home, "JAVA_HOME");
        }
    }
    if let Some(path) = places.env.get("PATH") {
        let exe = format!("java{}", std::env::consts::EXE_SUFFIX);
        for dir in std::env::split_paths(path) {
            let java = dir.join(&exe);
            if !java.is_file() {
                continue;
            }
            // Through links (`/usr/bin/java`, version manager shims) to the real JDK.
            let real = std::fs::canonicalize(&java).unwrap_or(java);
            if let Some(dir) = real.parent().and_then(Path::parent) {
                for home in jdk_homes(dir) {
                    consider(home, "PATH");
                }
            }
        }
    }
    for (how, container) in places.containers() {
        for dir in subfolders(&container) {
            for home in jdk_homes(&dir) {
                consider(home, &how);
            }
        }
    }
    found
}

#[cfg(test)]
#[path = "detect_test.rs"]
mod tests;
