//! Finding the Maven distributions on this machine.
//!
//! A Maven home is a folder with `bin/mvn` and `lib/maven-core-<version>.jar`, which says its
//! version. They are looked for, in order, at `MAVEN_HOME` and `M2_HOME`, behind `mvn` on the
//! `PATH` (Homebrew's `libexec` layout included), in Homebrew's cellar, in the version managers'
//! folders (SDKMAN!, asdf, mise, Scoop), in the distributions the Maven Wrapper downloaded
//! (`~/.m2/wrapper/dists`), in the toolchains plugin's own folder and in the usual system
//! places. A home found twice (through a link) is listed once, under the first place.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use serde::Serialize;

/// A Maven distribution, in the toolchains plugin's shape.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FoundMaven {
    pub kind: &'static str,
    pub version: String,
    pub arch: &'static str,
    pub home: PathBuf,
    pub source: Source,
    pub executables: BTreeMap<String, PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Source {
    Detected { how: String },
}

/// Where to look.
#[derive(Debug, Clone, Default)]
pub struct Places {
    pub env: BTreeMap<String, String>,
    pub home: Option<PathBuf>,
    /// Folders whose subfolders may be Maven homes, with the name of the place.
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
        if cfg!(windows) {
            for key in ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"] {
                if let Some(root) = env.get(key) {
                    add("system", PathBuf::from(root));
                    add("system", PathBuf::from(root).join("Apache"));
                    add(
                        "system",
                        PathBuf::from(root).join("Apache Software Foundation"),
                    );
                }
            }
        } else {
            for cellar in [
                "/opt/homebrew/Cellar",
                "/usr/local/Cellar",
                "/home/linuxbrew/.linuxbrew/Cellar",
            ] {
                for formula in ["maven", "maven@3"] {
                    add("homebrew", Path::new(cellar).join(formula));
                }
            }
            add("system", "/usr/share".into());
            add("system", "/opt".into());
            add("system", "/usr/local".into());
            add("system", "/usr/local/lib".into());
        }
        Self { env, home, system }
    }

    fn var(&self, name: &str) -> Option<PathBuf> {
        self.env
            .get(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    }

    /// Folders whose subfolders may be Maven homes, in the order they are searched.
    fn containers(&self) -> Vec<(String, PathBuf)> {
        let mut out = Vec::new();
        let home = self.home.as_deref();
        let at = |var: &str, default: Option<PathBuf>| self.var(var).or(default);
        let mut add = |name: &str, path: Option<PathBuf>| {
            if let Some(path) = path {
                out.push((name.to_string(), path));
            }
        };
        add(
            "sdkman",
            at("SDKMAN_DIR", home.map(|h| h.join(".sdkman"))).map(|d| d.join("candidates/maven")),
        );
        add(
            "asdf",
            at("ASDF_DATA_DIR", home.map(|h| h.join(".asdf"))).map(|d| d.join("installs/maven")),
        );
        add(
            "mise",
            at("MISE_DATA_DIR", home.map(|h| h.join(".local/share/mise")))
                .map(|d| d.join("installs/maven")),
        );
        add(
            "scoop",
            at("SCOOP", home.map(|h| h.join("scoop"))).map(|d| d.join("apps/maven")),
        );
        add(
            "devforge",
            home.map(|h| h.join(".devforge/toolchains/maven")),
        );
        out.extend(self.system.iter().cloned());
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

fn mvn(home: &Path) -> PathBuf {
    home.join("bin").join(MVN)
}

/// The launcher's file name.
pub(crate) const MVN: &str = if cfg!(windows) { "mvn.cmd" } else { "mvn" };

/// The version `lib/maven-core-<version>.jar` names.
pub fn version_of(home: &Path) -> Option<String> {
    if !mvn(home).is_file() {
        return None;
    }
    std::fs::read_dir(home.join("lib"))
        .ok()?
        .flatten()
        .find_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let version = name.strip_prefix("maven-core-")?.strip_suffix(".jar")?;
            (!version.is_empty()).then(|| version.to_string())
        })
}

/// The Maven home `dir` is: itself, or Homebrew's `libexec` inside it.
fn home_in(dir: &Path) -> Option<PathBuf> {
    [dir.to_path_buf(), dir.join("libexec")]
        .into_iter()
        .find(|home| version_of(home).is_some())
}

/// The Maven at `home`, as the toolchains plugin records it.
pub fn describe(home: &Path, how: &str) -> Option<FoundMaven> {
    let version = version_of(home)?;
    let executables = BTreeMap::from([("mvn".to_string(), mvn(home))]);
    Some(FoundMaven {
        kind: "maven",
        version,
        arch: "any",
        home: home.to_path_buf(),
        source: Source::Detected { how: how.into() },
        executables,
    })
}

/// The `mvn` the `PATH` reaches, as a home.
fn on_path(places: &Places) -> Option<PathBuf> {
    let path = places.env.get("PATH").or_else(|| places.env.get("Path"))?;
    std::env::split_paths(path).find_map(|dir| {
        let real = std::fs::canonicalize(dir.join(MVN)).ok()?;
        // <home>/bin/mvn, or Homebrew's <prefix>/bin/mvn script next to libexec/.
        home_in(real.parent()?.parent()?)
    })
}

/// The distributions the Maven Wrapper downloaded: `dists/<name>/<hash>/<home>`.
fn wrapper_homes(places: &Places) -> Vec<PathBuf> {
    let user = places
        .var("MAVEN_USER_HOME")
        .or_else(|| places.home.as_ref().map(|h| h.join(".m2")));
    let Some(dists) = user.map(|u| u.join("wrapper/dists")) else {
        return Vec::new();
    };
    let mut homes = Vec::new();
    for name in subfolders(&dists) {
        for hash in subfolders(&name) {
            homes.extend(home_in(&hash));
            homes.extend(subfolders(&hash).iter().filter_map(|dir| home_in(dir)));
        }
    }
    homes
}

/// Every Maven distribution found in `places`.
pub fn detect(places: &Places) -> Vec<FoundMaven> {
    let mut found = Vec::new();
    let mut seen = BTreeSet::new();
    let mut add = |home: PathBuf, how: &str| {
        let key = std::fs::canonicalize(&home).unwrap_or_else(|_| home.clone());
        if seen.insert(key)
            && let Some(maven) = describe(&home, how)
        {
            found.push(maven);
        }
    };
    for var in ["MAVEN_HOME", "M2_HOME"] {
        if let Some(home) = places.var(var).and_then(|dir| home_in(&dir)) {
            add(home, var);
        }
    }
    if let Some(home) = on_path(places) {
        add(home, "PATH");
    }
    for home in wrapper_homes(places) {
        add(home, "wrapper");
    }
    for (how, container) in places.containers() {
        for dir in subfolders(&container) {
            if how == "system" {
                let name = dir
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                // Only Maven's own folders among everything else there.
                if !(name.starts_with("maven") || name.starts_with("apache-maven")) {
                    continue;
                }
            }
            if let Some(home) = home_in(&dir) {
                add(home, &how);
            }
        }
    }
    found
}

/// The Maven unpacked in `dir`: `dir` itself or its one subfolder holding one.
pub fn verify(dir: &Path) -> Result<FoundMaven> {
    let shown = dir.display().to_string();
    let homes: Vec<PathBuf> = match home_in(dir) {
        Some(home) => vec![home],
        None => subfolders(dir)
            .iter()
            .filter_map(|sub| home_in(sub))
            .collect(),
    };
    match homes.as_slice() {
        [home] => describe(home, "download")
            .ok_or_else(|| Error::new("maven.not-found").with("dir", shown)),
        [] => Err(Error::new("maven.not-found").with("dir", shown)),
        _ => Err(Error::new("maven.ambiguous").with("dir", shown)),
    }
}

#[cfg(test)]
#[path = "detect_test.rs"]
mod tests;
