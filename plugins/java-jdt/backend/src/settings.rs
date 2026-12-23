//! The project model as JDT LS settings: its Java source folders and the jars its modules use.
//!
//! A project of plain folders is handed over as JDT LS's "invisible project": the IDE's model
//! (what the project importers found) gives its source paths and referenced libraries, again
//! whenever the model changes, and JDT LS's own importers are off.
//!
//! JDT LS makes no invisible project of sources whose folder above `src` holds a build file
//! (`pom.xml`, `build.gradle`...): it leaves such sources to its Maven and Gradle importers.
//! So when the model came from Maven or Gradle, the matching importer of JDT LS is turned on
//! and reads the project itself; otherwise the project's own classes would resolve nowhere.
//!
//! JDT LS's importers look for build files in every folder of the project, hidden ones too: a
//! copy of the project in `.claude/worktrees/…` or in a tool's `.runtime/…`, with the same
//! groupId and artifactId, would be imported first and the real one refused as a duplicate,
//! its files left as "non-project files". The folders the IDE's own importers skip (hidden ones)
//! are excluded from JDT LS's imports too (`java.import.exclusions`, see [`exclusions`]).
//!
//! The JDKs registered on this machine are the server's runtimes (`java.configuration.runtimes`),
//! one per Java version, the project's own JDK the default: without them the server compiles
//! against the Java it runs on, a runtime with no sources, and shows the JDK's classes
//! decompiled (see [`runtimes`]).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

/// The local path of a model path (`file:///…`); `None` for other schemes.
pub fn local(path: &str) -> Option<PathBuf> {
    let rest = path.strip_prefix("file://")?;
    // `file:///C:/x` on Windows.
    let bytes = rest.as_bytes();
    if cfg!(windows) && bytes.len() > 2 && bytes[0] == b'/' && bytes[2] == b':' {
        return Some(PathBuf::from(&rest[1..]));
    }
    Some(PathBuf::from(rest))
}

/// `path` relative to `root` with `/` between its parts; `None` when it is not inside.
fn relative(root: &Path, path: &Path) -> Option<String> {
    let inside = path.strip_prefix(root).ok()?;
    let parts: Vec<String> = inside
        .components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect();
    Some(if parts.is_empty() {
        ".".to_string()
    } else {
        parts.join("/")
    })
}

/// What the model of the project at `root` (`workspace/get`'s `project`) gives JDT LS.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Model {
    /// Java source folders, relative to the project folder.
    pub source_paths: BTreeSet<String>,
    /// Jars the modules use, with their source jars when known.
    pub libraries: BTreeMap<PathBuf, Option<PathBuf>>,
    /// The project importers the Java modules came from (`maven`, `gradle`...).
    pub importers: BTreeSet<String>,
    /// The JDKs the server compiles against (see [`runtimes`]).
    pub runtimes: Vec<Runtime>,
    /// The project folder.
    pub root: Option<PathBuf>,
}

/// The folders JDT LS's own defaults leave out of imports, kept when the setting is given.
const DEFAULT_EXCLUSIONS: [&str; 4] = [
    "**/node_modules/**",
    "**/.metadata/**",
    "**/archetype-resources/**",
    "**/META-INF/maven/**",
];

/// The glob patterns of the folders the server's importers leave out: its defaults, and the
/// hidden folders of the project at `root`, at any depth below it (only below it: a project
/// that is itself in a hidden folder is still imported).
pub fn exclusions(root: Option<&Path>) -> Vec<String> {
    let mut patterns: Vec<String> = DEFAULT_EXCLUSIONS.iter().map(|p| p.to_string()).collect();
    if let Some(root) = root {
        let mut base = String::new();
        for c in root.to_string_lossy().replace('\\', "/").chars() {
            if matches!(c, '*' | '?' | '[' | ']' | '{' | '}' | '\\') {
                base.push('\\');
            }
            base.push(c);
        }
        let base = base.trim_end_matches('/');
        patterns.push(format!("{base}/.*/**"));
        patterns.push(format!("{base}/**/.*/**"));
    }
    patterns
}

/// A JDK on this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Jdk {
    pub home: PathBuf,
    /// As the JDK names it: `21.0.5+11`, `1.8.0_202`, `8.0.442`.
    pub version: String,
}

/// A JDK as the server's runtime: the execution environment it stands for (`JavaSE-21`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Runtime {
    pub name: String,
    pub path: PathBuf,
    pub default: bool,
}

/// The numbers of `version`, in order: `21.0.5+11` → `[21, 0, 5, 11]`.
fn numbers(version: &str) -> Vec<u64> {
    version
        .split(|c: char| !c.is_ascii_digit())
        .filter_map(|part| part.parse().ok())
        .collect()
}

/// The Java version `version` is of: `1.8.0_202` and `8.0.442` are both 8.
fn major(version: &str) -> Option<u64> {
    match numbers(version)[..] {
        [1, minor, ..] => Some(minor),
        [major, ..] => Some(major),
        [] => None,
    }
}

/// The execution environment of Java `major`, as the server names it.
fn environment(major: u64) -> Option<String> {
    match major {
        5 => Some("J2SE-1.5".to_string()),
        6..=8 => Some(format!("JavaSE-1.{major}")),
        9.. => Some(format!("JavaSE-{major}")),
        _ => None,
    }
}

/// Whether the JDK at `home` brings its classes' sources.
fn has_sources(home: &Path) -> bool {
    home.join("lib/src.zip").is_file() || home.join("src.zip").is_file()
}

/// The server's runtimes from the JDKs on this machine: one per Java version, `chosen` (the
/// project's JDK) for its own version and the default, else for each version one that brings
/// its sources, newest first.
pub fn runtimes(jdks: &[Jdk], chosen: Option<&Path>) -> Vec<Runtime> {
    let mut best: BTreeMap<u64, &Jdk> = BTreeMap::new();
    for jdk in jdks {
        let Some(major) = major(&jdk.version) else {
            continue;
        };
        let rank = |jdk: &Jdk| {
            (
                Some(jdk.home.as_path()) == chosen,
                has_sources(&jdk.home),
                numbers(&jdk.version),
            )
        };
        let better = best.get(&major).is_none_or(|known| rank(jdk) > rank(known));
        if better {
            best.insert(major, jdk);
        }
    }
    best.into_iter()
        .filter_map(|(major, jdk)| {
            Some(Runtime {
                name: environment(major)?,
                path: jdk.home.clone(),
                default: Some(jdk.home.as_path()) == chosen,
            })
        })
        .collect()
}

impl Model {
    pub fn read(root: &Path, project: &Value) -> Self {
        let mut model = Self {
            root: Some(root.to_path_buf()),
            ..Self::default()
        };
        let empty = serde_json::Map::new();
        let modules = project["modules"].as_object().unwrap_or(&empty);
        let libraries = project["libraries"].as_object().unwrap_or(&empty);
        for module in modules.values() {
            if module["kind"].as_str() != Some("java") {
                continue;
            }
            if let Some(source) = module["source"].as_str() {
                model.importers.insert(source.to_string());
            }
            for content in module["contentRoots"].as_array().into_iter().flatten() {
                for source in content["sourceRoots"].as_array().into_iter().flatten() {
                    let java = matches!(source["kind"].as_str(), Some("main" | "test"));
                    let path = source["path"].as_str().and_then(local);
                    if let (true, Some(path)) = (java, path)
                        && let Some(relative) = relative(root, &path)
                    {
                        model.source_paths.insert(relative);
                    }
                }
            }
            for dependency in module["dependencies"].as_array().into_iter().flatten() {
                if dependency["target"]["kind"].as_str() != Some("library") {
                    continue;
                }
                let Some(library) = dependency["target"]["name"]
                    .as_str()
                    .and_then(|name| libraries.get(name))
                else {
                    continue;
                };
                let sources = library["sources"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find_map(|s| s.as_str().and_then(local));
                for jar in library["classes"].as_array().into_iter().flatten() {
                    if let Some(jar) = jar.as_str().and_then(local) {
                        let known = model.libraries.entry(jar).or_insert(None);
                        if known.is_none() {
                            known.clone_from(&sources);
                        }
                    }
                }
            }
        }
        model
    }

    /// Whether some Java module came from the importer `id` (an importer's own id, or a
    /// plugin's importer ending in it).
    pub fn imported_by(&self, id: &str) -> bool {
        self.importers.iter().any(|source| {
            source == id
                || source.ends_with(&format!("/{id}"))
                || source.ends_with(&format!(".{id}"))
        })
    }

    /// Which of JDT LS's own importers are on: Maven, Gradle.
    pub fn imports(&self) -> (bool, bool) {
        (self.imported_by("maven"), self.imported_by("gradle"))
    }

    /// The settings JDT LS is configured with (`{java: …}`).
    pub fn settings(&self) -> Value {
        let mut project = json!({});
        // With no model, JDT LS finds the source folders from the packages of the files.
        if !self.source_paths.is_empty() {
            project["sourcePaths"] = json!(self.source_paths);
        }
        let include: Vec<String> = self
            .libraries
            .keys()
            .map(|jar| jar.display().to_string())
            .collect();
        let sources: BTreeMap<String, String> = self
            .libraries
            .iter()
            .filter_map(|(jar, sources)| {
                Some((
                    jar.display().to_string(),
                    sources.as_ref()?.display().to_string(),
                ))
            })
            .collect();
        project["referencedLibraries"] = json!({ "include": include, "sources": sources });
        let mut configuration = json!({ "updateBuildConfiguration": "disabled" });
        // With none, the server keeps the runtimes it has.
        if !self.runtimes.is_empty() {
            let runtimes: Vec<Value> = self
                .runtimes
                .iter()
                .map(|runtime| {
                    let mut entry = json!({
                        "name": runtime.name,
                        "path": runtime.path.display().to_string(),
                    });
                    if runtime.default {
                        entry["default"] = json!(true);
                    }
                    entry
                })
                .collect();
            configuration["runtimes"] = json!(runtimes);
        }
        json!({
            "java": {
                "import": {
                    "maven": { "enabled": self.imported_by("maven") },
                    "gradle": { "enabled": self.imported_by("gradle") },
                    "exclusions": exclusions(self.root.as_deref()),
                },
                "project": project,
                "autobuild": { "enabled": true },
                // A method comes with empty parentheses, the cursor in them: names of
                // parameters written as arguments would have to be deleted.
                "completion": { "guessMethodArguments": "off" },
                "configuration": configuration,
            }
        })
    }
}

#[cfg(test)]
#[path = "settings_test.rs"]
mod tests;
