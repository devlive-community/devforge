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
}

impl Model {
    pub fn read(root: &Path, project: &Value) -> Self {
        let mut model = Self::default();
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
        json!({
            "java": {
                "import": {
                    "maven": { "enabled": self.imported_by("maven") },
                    "gradle": { "enabled": self.imported_by("gradle") },
                },
                "project": project,
                "autobuild": { "enabled": true },
                "configuration": { "updateBuildConfiguration": "disabled" },
            }
        })
    }
}

#[cfg(test)]
#[path = "settings_test.rs"]
mod tests;
