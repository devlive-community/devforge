//! The full import: the project read the way Maven reads it (effective POMs, profiles,
//! transitive dependencies with conflicts settled, missing jars downloaded), by the plugin's
//! Java code (`jvm/maven-bridge`, `maven/import`) in a sidecar of the JVM Bridge plugin, which
//! this plugin depends on.
//!
//! It runs in the background after the fast import ([`crate::import`]) answered. Its answer
//! is kept on disk by a fingerprint of the project's POMs and the user's settings: while they
//! stay the same, an import [`refine`]s the fast model with it at once.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use serde_json::{Map, Value, json};

use crate::import::{file_url, tidy};

/// The JVM Bridge plugin's service.
pub const INTERFACE: &str = "devforge:jvm-bridge/sidecar@1.0.0";
/// What the sidecar is for, as the JVM Bridge plugin keeps it.
pub const PURPOSE: &str = "import";
/// The Java method that imports.
pub const METHOD: &str = "maven/import";
/// The longest a full import may take.
pub const TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30 * 60);
/// The prefix of the full import tasks' keys; the project follows.
pub const TASK_PREFIX: &str = "full-import:";

/// What the user's `settings.xml` says for resolving.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Settings {
    pub offline: bool,
    /// `(id, url, mirrorOf)`.
    pub mirrors: Vec<(String, String, String)>,
    pub active_profiles: Vec<String>,
    /// Profiles switched off; never in `settings.xml`, only by the user's choice.
    pub inactive_profiles: Vec<String>,
}

/// Reads `settings.xml` text; nothing for text that is not one.
pub fn parse_settings(text: &str) -> Settings {
    let Some(root) = crate::xml::parse(text) else {
        return Settings::default();
    };
    let mirrors = root
        .child("mirrors")
        .map(|mirrors| {
            mirrors
                .children("mirror")
                .filter_map(|mirror| {
                    let text = |name: &str| mirror.text_at(&[name]).map(str::trim);
                    match (text("id"), text("url"), text("mirrorOf")) {
                        (Some(id), Some(url), Some(of)) if !url.is_empty() && !of.is_empty() => {
                            Some((id.to_string(), url.to_string(), of.to_string()))
                        }
                        _ => None,
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    let active_profiles = root
        .child("activeProfiles")
        .map(|list| {
            list.children("activeProfile")
                .filter_map(|p| p.text_at(&[]).map(|t| t.trim().to_string()))
                .filter(|p| !p.is_empty())
                .collect()
        })
        .unwrap_or_default();
    Settings {
        offline: root.text_at(&["offline"]).map(str::trim) == Some("true"),
        mirrors,
        active_profiles,
        inactive_profiles: Vec::new(),
    }
}

/// The POM files of the modules of a fast import's answer, in its order.
pub fn poms_of(model: &Value) -> Vec<PathBuf> {
    model["modules"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|module| module["properties"]["maven"]["pom"].as_str())
        .map(PathBuf::from)
        .collect()
}

/// What `maven/import` is asked.
pub fn request(poms: &[PathBuf], repository: &Path, settings: &Settings) -> Value {
    json!({
        "poms": poms.iter().map(|p| p.display().to_string()).collect::<Vec<_>>(),
        "localRepository": repository.display().to_string(),
        "offline": settings.offline,
        "mirrors": settings.mirrors.iter().map(|(id, url, of)| {
            json!({ "id": id, "url": url, "mirrorOf": of })
        }).collect::<Vec<_>>(),
        "activeProfiles": settings.active_profiles,
        "inactiveProfiles": settings.inactive_profiles,
    })
}

/// FNV-1a, 64 bits: stable across runs and builds.
fn fnv(hash: &mut u64, bytes: &[u8]) {
    for byte in bytes {
        *hash ^= u64::from(*byte);
        *hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
}

const FNV_START: u64 = 0xcbf2_9ce4_8422_2325;

/// The shape of the answer the plugin keeps: a new one makes every kept answer out of date.
const FORMAT: &str = "2";

/// What the full import's answer depends on: the POMs (their paths and contents), the settings'
/// text and the user's choices for the project.
pub fn fingerprint(poms: &[PathBuf], settings: &str, choices: &str) -> String {
    let mut hash = FNV_START;
    fnv(&mut hash, FORMAT.as_bytes());
    fnv(&mut hash, &[0]);
    for pom in poms {
        fnv(&mut hash, pom.display().to_string().as_bytes());
        fnv(&mut hash, &[0]);
        fnv(&mut hash, &std::fs::read(pom).unwrap_or_default());
        fnv(&mut hash, &[0]);
    }
    fnv(&mut hash, settings.as_bytes());
    fnv(&mut hash, &[0]);
    fnv(&mut hash, choices.as_bytes());
    format!("{hash:016x}")
}

/// A file name for what is kept of the project at `root`.
pub fn key(root: &Path) -> String {
    let mut hash = FNV_START;
    fnv(&mut hash, root.display().to_string().as_bytes());
    format!("{hash:016x}")
}

/// Where the answer for the project at `root` is kept in the plugin's data folder.
pub fn cache_file(data: &Path, root: &Path) -> PathBuf {
    data.join("full-import").join(format!("{}.json", key(root)))
}

/// The kept answer for `root` and the fingerprint it was made for.
pub fn load(data: &Path, root: &Path) -> Option<(String, Value)> {
    let text = std::fs::read_to_string(cache_file(data, root)).ok()?;
    let kept: Value = serde_json::from_str(&text).ok()?;
    let fingerprint = kept["fingerprint"].as_str()?.to_string();
    (kept["root"] == root.display().to_string()).then(|| (fingerprint, kept["answer"].clone()))
}

/// Keeps `answer` for `root` and `fingerprint`.
pub fn save(data: &Path, root: &Path, fingerprint: &str, answer: &Value) -> Result<()> {
    let file = cache_file(data, root);
    let io = |e: std::io::Error| {
        Error::new("maven.io")
            .with("path", file.display().to_string())
            .with("reason", e.to_string())
    };
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(io)?;
    }
    let kept = json!({
        "root": root.display().to_string(),
        "fingerprint": fingerprint,
        "answer": answer,
    });
    let partial = file.with_extension("part");
    std::fs::write(&partial, kept.to_string()).map_err(io)?;
    std::fs::rename(&partial, &file).map_err(io)
}

/// The jars of the plugin's package, relative to it, for the sidecar's class path.
pub fn classpath(plugin_dir: &Path) -> Vec<String> {
    let mut jars: Vec<String> = std::fs::read_dir(plugin_dir.join("lib"))
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".jar"))
        .map(|name| format!("lib/{name}"))
        .collect();
    jars.sort();
    jars
}

/// The platform's scope of a Maven scope; `None` for those that put nothing on a path.
fn scope(written: &str) -> Option<&'static str> {
    match written {
        "" | "compile" => Some("compile"),
        "provided" | "system" => Some("provided"),
        "runtime" => Some("runtime"),
        "test" => Some("test"),
        _ => None,
    }
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

/// The library entity of a resolved dependency, and its name.
fn library(dependency: &Value) -> (String, Value) {
    let (group, artifact, version) = (
        text(dependency, "groupId"),
        text(dependency, "artifactId"),
        text(dependency, "version"),
    );
    let classifier = text(dependency, "classifier");
    let mut name = format!("maven:{group}:{artifact}");
    let mut coordinates = format!("{group}:{artifact}:{version}");
    if !classifier.is_empty() {
        name.push(':');
        name.push_str(classifier);
        coordinates.push(':');
        coordinates.push_str(classifier);
    }
    name.push(':');
    name.push_str(version);
    let mut entity = Map::new();
    entity.insert("name".into(), json!(name));
    entity.insert("coordinates".into(), json!(coordinates));
    if let Some(file) = dependency["file"].as_str().map(Path::new)
        && file.is_file()
    {
        entity.insert("classes".into(), json!([file_url(file)]));
        let base = if classifier.is_empty() {
            format!("{artifact}-{version}")
        } else {
            format!("{artifact}-{version}-{classifier}")
        };
        for (key, suffix) in [("sources", "sources"), ("docs", "javadoc")] {
            let beside = file.with_file_name(format!("{base}-{suffix}.jar"));
            if beside.is_file() {
                entity.insert(key.into(), json!([file_url(&beside)]));
            }
        }
    }
    (name, Value::Object(entity))
}

/// The source roots of a module the full import read, those that are there.
fn source_roots(dir: &Path, build: &Value) -> Vec<Value> {
    let mut roots: Vec<(PathBuf, &str)> = Vec::new();
    let mut add = |path: PathBuf, kind: &'static str| {
        // Maven leaves `..` in folders written relative to the module.
        let path = tidy(&path);
        if path.is_dir() && path.starts_with(dir) && !roots.iter().any(|(p, _)| p == &path) {
            roots.push((path, kind));
        }
    };
    let path = |key: &str, fallback: &str| {
        build[key]
            .as_str()
            .map_or_else(|| dir.join(fallback), PathBuf::from)
    };
    add(path("sourceDirectory", "src/main/java"), "main");
    add(dir.join("src/main/kotlin"), "main");
    add(path("testSourceDirectory", "src/test/java"), "test");
    add(dir.join("src/test/kotlin"), "test");
    for (key, kind) in [
        ("resources", "resources"),
        ("testResources", "test-resources"),
    ] {
        for folder in build[key].as_array().into_iter().flatten() {
            if let Some(folder) = folder.as_str() {
                add(PathBuf::from(folder), kind);
            }
        }
    }
    roots
        .into_iter()
        .map(|(path, kind)| json!({ "path": file_url(&path), "kind": kind }))
        .collect()
}

/// The fast import's `model` with what the full import's `answer` knows: each module it read
/// gets its resolved dependencies (transitive ones included), source folders and language
/// level; the others stay as the fast import saw them.
pub fn refine(model: &Value, answer: &Value) -> Value {
    let full: BTreeMap<&str, &Value> = answer["modules"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|module| Some((module["pom"].as_str()?, module)))
        .collect();
    let modules = model["modules"].as_array().cloned().unwrap_or_default();
    let in_reactor: BTreeMap<(String, String), String> = modules
        .iter()
        .map(|module| {
            let maven = &module["properties"]["maven"];
            (
                (
                    text(maven, "groupId").to_string(),
                    text(maven, "artifactId").to_string(),
                ),
                text(module, "name").to_string(),
            )
        })
        .collect();
    let mut libraries: BTreeMap<String, Value> = model["libraries"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|library| Some((library["name"].as_str()?.to_string(), library.clone())))
        .collect();
    let mut refined = Vec::new();
    for mut module in modules {
        let pom = module["properties"]["maven"]["pom"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        let Some(read) = full.get(pom.as_str()) else {
            refined.push(module);
            continue;
        };
        let name = text(&module, "name").to_string();
        let mut dependencies = vec![json!({ "target": { "kind": "sdk" }, "scope": "compile" })];
        let mut seen = BTreeSet::new();
        for dependency in read["dependencies"].as_array().into_iter().flatten() {
            let Some(scope) = scope(text(dependency, "scope")) else {
                continue;
            };
            let key = (
                text(dependency, "groupId").to_string(),
                text(dependency, "artifactId").to_string(),
            );
            let target = match in_reactor.get(&key) {
                Some(module) if *module == name => continue,
                Some(module) => json!({ "kind": "module", "name": module }),
                None if text(dependency, "extension") != "jar" => continue,
                None => {
                    let (library_name, entity) = library(dependency);
                    libraries.insert(library_name.clone(), entity);
                    json!({ "kind": "library", "name": library_name })
                }
            };
            if seen.insert(target.to_string()) {
                dependencies.push(json!({ "target": target, "scope": scope }));
            }
        }
        module["dependencies"] = json!(dependencies);
        let dir = Path::new(&pom)
            .parent()
            .unwrap_or(Path::new(""))
            .to_path_buf();
        let build = &read["build"];
        if let Some(root) = module["contentRoots"]
            .as_array_mut()
            .and_then(|roots| roots.first_mut())
        {
            root["sourceRoots"] = json!(source_roots(&dir, build));
            if let Some(output) = build["directory"].as_str() {
                root["excluded"] = json!([file_url(Path::new(output))]);
            }
        }
        let is_java = module["kind"] == "java";
        let properties = &mut module["properties"];
        let compiler = &read["compiler"];
        if let Some(level) = compiler["release"]
            .as_str()
            .or_else(|| compiler["source"].as_str())
        {
            properties["java"]["languageLevel"] = json!(level);
        }
        // Where Maven compiles the classes to, as it says.
        for (key, field) in [
            ("output", "outputDirectory"),
            ("testOutput", "testOutputDirectory"),
        ] {
            if let Some(dir) = build[field].as_str()
                && is_java
            {
                properties["java"][key] = json!(file_url(Path::new(dir)));
            }
        }
        if let Some(version) = read["version"].as_str() {
            properties["maven"]["version"] = json!(version);
        }
        properties["maven"]["resolved"] = json!(true);
        refined.push(module);
    }
    let used: BTreeSet<String> = refined
        .iter()
        .flat_map(|module| {
            module["dependencies"]
                .as_array()
                .cloned()
                .unwrap_or_default()
        })
        .filter(|dependency| dependency["target"]["kind"] == "library")
        .filter_map(|dependency| dependency["target"]["name"].as_str().map(str::to_string))
        .collect();
    let mut out = model.clone();
    out["modules"] = json!(refined);
    out["libraries"] = json!(
        libraries
            .into_iter()
            .filter(|(name, _)| used.contains(name))
            .map(|(_, library)| library)
            .collect::<Vec<_>>()
    );
    out
}

/// The full import's failure as the user reads it in the plugin's words: the plugin's own
/// codes and cancelling as they are, others (the JVM Bridge plugin's, the IDE's) inside
/// `maven.full-import-failed`.
pub fn failure(error: Error) -> Error {
    let code = error.code().to_string();
    if code.starts_with("maven.") || code == Error::CANCELLED || code == "task.cancelled" {
        error
    } else {
        Error::new("maven.full-import-failed").with("reason", code)
    }
}

#[cfg(test)]
#[path = "full_test.rs"]
mod tests;
