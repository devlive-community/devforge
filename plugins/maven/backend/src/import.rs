//! The fast import: a Maven project's model from its POM files alone, without running Maven,
//! in milliseconds. The root `pom.xml` and the modules it lists (and theirs) become modules of
//! the project model, with their source folders, the build folder left out, the other modules
//! they depend on and the libraries they use from the local repository. What needs Maven to
//! know, such as transitive dependencies and plugin-generated sources, is left to the full
//! import.
//!
//! A project with no `pom.xml` of its own may hold Maven projects in folders below it (a
//! `backend/` beside a `frontend/`, say): those found within [`ROOT_DEPTH`] folders, not
//! inside another one found, are imported together (see [`maven_roots`]).
//!
//! The answer has the platform's project model shape (`devforge-workspace`): `{modules,
//! libraries}`, paths as `file://` paths.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Component, Path, PathBuf};

use devforge_base::{Error, Result};
use serde_json::{Map, Value, json};

use crate::pom::{
    Dependency, DiskPoms, Effective, Pom, Poms, effective, interpolate, repository_path,
};

/// How many POMs one import reads as modules, at most.
const MAX_MODULES: usize = 2_000;
/// How many folders below the project a Maven project is looked for, when the project has no
/// `pom.xml` of its own. The importer's `patterns` in plugin.toml match the same depth.
pub const ROOT_DEPTH: usize = 2;
/// Folders not looked in for Maven projects (besides hidden ones): dependencies and output.
const SKIPPED: &[&str] = &["node_modules", "target", "build", "dist", "out", "bin"];

/// The folders of the Maven projects of `project`: the project itself when it has a
/// `pom.xml`, else the folders within [`ROOT_DEPTH`] below it that have one, without those
/// inside another (a module's folder belongs to its parent's project). Sorted.
pub fn maven_roots(project: &Path) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    let mut pending = VecDeque::from([(project.to_path_buf(), 0)]);
    while let Some((dir, depth)) = pending.pop_front() {
        if dir.join("pom.xml").is_file() {
            roots.push(dir);
            continue;
        }
        if depth == ROOT_DEPTH {
            continue;
        }
        let Ok(listing) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut children: Vec<PathBuf> = listing
            .flatten()
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
            .filter(|entry| {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                !name.starts_with('.') && !SKIPPED.contains(&name.as_ref())
            })
            .map(|entry| entry.path())
            .collect();
        children.sort();
        pending.extend(children.into_iter().map(|child| (child, depth + 1)));
    }
    roots.sort();
    roots
}

/// The platform's text form of the local path `path`.
pub fn file_url(path: &Path) -> String {
    let mut text = String::from("file://");
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => {
                let raw = prefix.as_os_str().to_string_lossy().replace('\\', "/");
                let raw = raw.trim_start_matches("//?/").trim_start_matches("//");
                text.push('/');
                text.push_str(raw);
            }
            Component::RootDir | Component::CurDir => {}
            Component::ParentDir => text.push_str("/.."),
            Component::Normal(part) => {
                text.push('/');
                text.push_str(&part.to_string_lossy());
            }
        }
    }
    text
}

/// `path` without `.` and `..` steps.
pub(crate) fn tidy(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

/// A folder the POM names, relative to the module unless absolute.
fn folder(dir: &Path, written: &str) -> PathBuf {
    tidy(&dir.join(written))
}

/// One POM of the reactor, read.
struct Member {
    pom: Pom,
    effective: Effective,
    name: String,
}

/// The POMs of the reactor under `root_pom`, the root first.
fn reactor(root_pom: Pom, poms: &mut dyn Poms) -> Vec<Pom> {
    let mut found = Vec::new();
    let mut seen = BTreeSet::new();
    let mut queue = VecDeque::from([root_pom]);
    while let Some(pom) = queue.pop_front() {
        if !seen.insert(pom.file.clone()) || found.len() >= MAX_MODULES {
            continue;
        }
        for module in &pom.modules {
            let mut file = folder(pom.dir(), module);
            if !module.ends_with(".xml") {
                file = file.join("pom.xml");
            }
            if let Some(child) = poms.file(&file) {
                queue.push_back(child);
            }
        }
        found.push(pom);
    }
    found
}

fn scope(written: &str) -> Option<&'static str> {
    match written {
        "" | "compile" => Some("compile"),
        "provided" | "system" => Some("provided"),
        "runtime" => Some("runtime"),
        "test" => Some("test"),
        _ => None,
    }
}

fn classifier_of(dependency: &Dependency) -> String {
    if dependency.classifier.is_empty() && dependency.kind == "test-jar" {
        "tests".into()
    } else {
        dependency.classifier.clone()
    }
}

fn resolved(version: &str) -> bool {
    !version.is_empty() && !version.contains("${") && !version.starts_with(['[', '('])
}

/// The library entity of an external dependency, and its name.
fn library(dependency: &Dependency, repository: Option<&Path>) -> (String, Value) {
    let classifier = classifier_of(dependency);
    let (group, artifact, version) = (&dependency.group, &dependency.artifact, &dependency.version);
    let mut name = format!("maven:{group}:{artifact}");
    let mut coordinates = format!("{group}:{artifact}");
    if !classifier.is_empty() {
        name.push(':');
        name.push_str(&classifier);
    }
    let mut entity = Map::new();
    if resolved(version) {
        name.push(':');
        name.push_str(version);
        coordinates.push(':');
        coordinates.push_str(version);
        if let Some(repository) = repository {
            let file = |classifier: &str| {
                let path = repository_path(repository, group, artifact, version, classifier, "jar");
                path.is_file().then(|| vec![file_url(&path)])
            };
            if let Some(classes) = file(&classifier) {
                entity.insert("classes".into(), json!(classes));
            }
            let extra = |kind: &str| {
                if classifier.is_empty() {
                    kind.to_string()
                } else {
                    format!("{classifier}-{kind}")
                }
            };
            if let Some(sources) = file(&extra("sources")) {
                entity.insert("sources".into(), json!(sources));
            }
            if let Some(docs) = file(&extra("javadoc")) {
                entity.insert("docs".into(), json!(docs));
            }
        }
    }
    if !classifier.is_empty() {
        coordinates.push(':');
        coordinates.push_str(&classifier);
    }
    entity.insert("name".into(), json!(name));
    entity.insert("coordinates".into(), json!(coordinates));
    (name, Value::Object(entity))
}

/// The source roots of a module, those that are there.
fn source_roots(dir: &Path, effective: &Effective) -> Vec<Value> {
    let build = &effective.build;
    let mut roots = Vec::new();
    let mut add = |path: PathBuf, kind: &str| {
        if path.is_dir() && !roots.iter().any(|(p, _): &(PathBuf, String)| p == &path) {
            roots.push((path, kind.to_string()));
        }
    };
    let main = build.source_directory.as_deref().unwrap_or("src/main/java");
    add(folder(dir, main), "main");
    add(folder(dir, "src/main/kotlin"), "main");
    let test = build
        .test_source_directory
        .as_deref()
        .unwrap_or("src/test/java");
    add(folder(dir, test), "test");
    add(folder(dir, "src/test/kotlin"), "test");
    let defaults = |list: &[String], fallback: &str| -> Vec<String> {
        if list.is_empty() {
            vec![fallback.to_string()]
        } else {
            list.to_vec()
        }
    };
    for resource in defaults(&build.resources, "src/main/resources") {
        add(folder(dir, &resource), "resources");
    }
    for resource in defaults(&build.test_resources, "src/test/resources") {
        add(folder(dir, &resource), "test-resources");
    }
    roots
        .into_iter()
        .filter(|(path, _)| path.starts_with(dir))
        .map(|(path, kind)| json!({ "path": file_url(&path), "kind": kind }))
        .collect()
}

/// The language level a module compiles at: the compiler's `release`, else its `source`.
fn language_level(effective: &Effective) -> Option<String> {
    let property = |key: &str| {
        effective
            .properties
            .get(key)
            .map(|v| interpolate(v, &effective.properties))
    };
    effective
        .compiler
        .get("release")
        .cloned()
        .or_else(|| property("maven.compiler.release"))
        .or_else(|| effective.compiler.get("source").cloned())
        .or_else(|| property("maven.compiler.source"))
        .filter(|level| resolved(level))
}

/// The project model of the Maven project at `root`, its POMs read through `poms`.
pub fn import(root: &Path, poms: &mut dyn Poms, repository: Option<&Path>) -> Result<Value> {
    let root_file = root.join("pom.xml");
    if !root_file.is_file() {
        return Err(Error::new("maven.pom-missing").with("dir", root.display().to_string()));
    }
    let root_pom = poms.file(&root_file).ok_or_else(|| {
        Error::new("maven.pom-invalid").with("file", root_file.display().to_string())
    })?;
    let poms_read = reactor(root_pom, poms);

    // Names: the artifact id, or group and artifact when two modules share one.
    let mut members: Vec<Member> = poms_read
        .into_iter()
        .map(|pom| {
            let effective = effective(&pom, poms);
            Member {
                pom,
                effective,
                name: String::new(),
            }
        })
        .collect();
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for member in &members {
        *counts.entry(member.effective.artifact.clone()).or_default() += 1;
    }
    for member in &mut members {
        let artifact = &member.effective.artifact;
        member.name = if artifact.is_empty() {
            member
                .pom
                .dir()
                .file_name()
                .map_or_else(|| "root".into(), |n| n.to_string_lossy().into_owned())
        } else if counts.get(artifact).copied().unwrap_or(0) > 1 {
            format!("{}:{artifact}", member.effective.group)
        } else {
            artifact.clone()
        };
    }
    let in_reactor: BTreeMap<(String, String), String> = members
        .iter()
        .map(|m| {
            (
                (m.effective.group.clone(), m.effective.artifact.clone()),
                m.name.clone(),
            )
        })
        .collect();

    let mut libraries: BTreeMap<String, Value> = BTreeMap::new();
    let mut modules = Vec::new();
    for member in &members {
        let dir = member.pom.dir().to_path_buf();
        let effective = &member.effective;
        let mut dependencies = vec![json!({ "target": { "kind": "sdk" }, "scope": "compile" })];
        let mut seen = BTreeSet::new();
        for dependency in &effective.dependencies {
            let Some(scope) = scope(&dependency.scope) else {
                continue;
            };
            let target =
                match in_reactor.get(&(dependency.group.clone(), dependency.artifact.clone())) {
                    Some(module) if module != &member.name => {
                        json!({ "kind": "module", "name": module })
                    }
                    Some(_) => continue,
                    None if dependency.kind == "pom" => continue,
                    None => {
                        let (name, entity) = library(dependency, repository);
                        libraries.entry(name.clone()).or_insert(entity);
                        json!({ "kind": "library", "name": name })
                    }
                };
            if !seen.insert(target.to_string()) {
                continue;
            }
            dependencies.push(json!({ "target": target, "scope": scope }));
        }
        let output = folder(
            &dir,
            effective.build.directory.as_deref().unwrap_or("target"),
        );
        let mut maven = json!({
            "groupId": effective.group,
            "artifactId": effective.artifact,
            "version": effective.version,
            "packaging": effective.packaging,
            "pom": member.pom.file.display().to_string(),
            "parents": effective.parents,
        });
        if let Some(name) = &effective.name {
            maven["name"] = json!(interpolate(name, &effective.properties));
        }
        let mut properties = json!({ "maven": maven });
        if let Some(level) = language_level(effective) {
            properties["java"] = json!({ "languageLevel": level });
        }
        let kind = if effective.packaging == "pom" {
            "maven-aggregator"
        } else {
            "java"
        };
        if kind == "java" {
            // Where the classes are compiled to, for whoever runs or tests them.
            properties["java"]["output"] =
                json!(file_url(
                    &match effective.build.output_directory.as_deref() {
                        Some(written) => folder(&dir, written),
                        None => output.join("classes"),
                    }
                ));
            properties["java"]["testOutput"] =
                json!(file_url(
                    &match effective.build.test_output_directory.as_deref() {
                        Some(written) => folder(&dir, written),
                        None => output.join("test-classes"),
                    }
                ));
        }
        modules.push(json!({
            "name": member.name,
            "kind": kind,
            "contentRoots": [{
                "path": file_url(&dir),
                "sourceRoots": source_roots(&dir, effective),
                "excluded": [file_url(&output)],
            }],
            "dependencies": dependencies,
            "properties": properties,
        }));
    }
    Ok(json!({
        "modules": modules,
        "libraries": libraries.into_values().collect::<Vec<_>>(),
    }))
}

/// Where the local repository is: `localRepository` of the user's `settings.xml`, else
/// `~/.m2/repository`.
pub fn local_repository(home: &Path) -> PathBuf {
    let settings = home.join(".m2").join("settings.xml");
    let configured = std::fs::read_to_string(settings)
        .ok()
        .and_then(|text| crate::xml::parse(&text))
        .and_then(|root| root.text_at(&["localRepository"]).map(str::to_string))
        .map(|path| {
            let path = path.replace("${user.home}", &home.display().to_string());
            PathBuf::from(path)
        });
    configured.unwrap_or_else(|| home.join(".m2").join("repository"))
}

/// The fast import of the project at `root` with the user's local repository.
pub fn import_project(root: &Path, home: Option<&Path>) -> Result<Value> {
    let repository = home.map(local_repository);
    let mut poms = DiskPoms::new(repository.clone());
    import_all(root, &mut poms, repository.as_deref())
}

/// The project model of the Maven projects of `project` (see [`maven_roots`]), one model.
pub fn import_all(project: &Path, poms: &mut dyn Poms, repository: Option<&Path>) -> Result<Value> {
    let roots = maven_roots(project);
    match roots.as_slice() {
        [] => import(project, poms, repository),
        [root] => import(root, poms, repository),
        _ => {
            let mut modules = Vec::new();
            let mut libraries: BTreeMap<String, Value> = BTreeMap::new();
            for root in &roots {
                let model = import(root, poms, repository)?;
                modules.extend(model["modules"].as_array().cloned().unwrap_or_default());
                for library in model["libraries"].as_array().into_iter().flatten() {
                    if let Some(name) = library["name"].as_str() {
                        libraries
                            .entry(name.to_string())
                            .or_insert_with(|| library.clone());
                    }
                }
            }
            Ok(json!({
                "modules": modules,
                "libraries": libraries.into_values().collect::<Vec<_>>(),
            }))
        }
    }
}

#[cfg(test)]
#[path = "import_test.rs"]
mod tests;
