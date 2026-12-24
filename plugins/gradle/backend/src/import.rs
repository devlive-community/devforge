//! The project model of a Gradle build, from what Gradle's Tooling API answered on the sidecar
//! (`jvm/gradle-bridge`, the `IdeaProject` model).
//!
//! Every Gradle project becomes a module named as Gradle names it for IDEs: `java` when it has
//! source folders, else `gradle-aggregator`. Its dependencies come first on its SDK, then on
//! the other modules and the libraries Gradle resolved; IDE models list a library once per
//! scope it is in, and these are merged into the widest one (`compileOnly` and `runtimeOnly`
//! together are `compile`). Libraries are named `group:artifact:version` (the file's name for
//! a jar without coordinates) and carry the jar, sources and javadoc Gradle found. Classes are
//! said to be compiled to Gradle's conventional folders below the build folder
//! (`classes/java/main`, `resources/main` and their `test` siblings).
//!
//! Before Gradle answered for a build, it is one module with the conventional source folders
//! that are there ([`fallback`]). A project that is no build itself may hold builds in folders
//! below it ([`build_roots`], as the settings `gradle.nestedProjects` and
//! `gradle.nestedProjectsDepth` allow); their models are merged ([`merge_models`]).
//!
//! The answer has the platform's project model shape
//! (`devforge-workspace`): `{modules, libraries}`, paths as `file://` paths.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use devforge_process_sdk::roots::{Nested, project_roots};
use serde_json::{Map, Value, json};

/// The build files whose change makes the model out of date.
pub const BUILD_FILES: &[&str] = &[
    "settings.gradle",
    "settings.gradle.kts",
    "build.gradle",
    "build.gradle.kts",
    "gradle.properties",
];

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
    if text == "file://" {
        text.push('/');
    }
    text
}

fn url_of(value: &Value) -> Option<String> {
    value.as_str().map(|path| file_url(Path::new(path)))
}

/// How wide a scope is: a library in two scopes takes the widest.
fn rank(scope: &str) -> u8 {
    match scope {
        "compile" => 3,
        "provided" | "runtime" => 2,
        _ => 1,
    }
}

/// Merges the scope `next` into `current`.
fn merge(current: Option<&str>, next: &str) -> &'static str {
    let next: &'static str = match next {
        "COMPILE" | "compile" => "compile",
        "PROVIDED" | "provided" => "provided",
        "RUNTIME" | "runtime" => "runtime",
        _ => "test",
    };
    match current {
        None => next,
        Some(current) if current == next => next,
        // Needed to compile and to run: what `compile` means.
        Some("provided") if next == "runtime" => "compile",
        Some("runtime") if next == "provided" => "compile",
        Some(current) if rank(current) >= rank(next) => match current {
            "compile" => "compile",
            "provided" => "provided",
            "runtime" => "runtime",
            _ => "test",
        },
        Some(_) => next,
    }
}

/// A library's name and its entity.
fn library(dependency: &Value) -> Option<(String, Value)> {
    let file = dependency["file"].as_str()?;
    let text = |name: &str| dependency[name].as_str().filter(|s| !s.is_empty());
    let coordinates = match (text("group"), text("artifact"), text("version")) {
        (Some(group), Some(artifact), Some(version)) => {
            Some(format!("{group}:{artifact}:{version}"))
        }
        _ => None,
    };
    let name = coordinates.clone().unwrap_or_else(|| {
        Path::new(file).file_name().map_or_else(
            || file.to_string(),
            |name| name.to_string_lossy().into_owned(),
        )
    });
    let mut entity = Map::new();
    entity.insert("name".into(), json!(name));
    entity.insert("classes".into(), json!([file_url(Path::new(file))]));
    if let Some(sources) = url_of(&dependency["source"]) {
        entity.insert("sources".into(), json!([sources]));
    }
    if let Some(docs) = url_of(&dependency["javadoc"]) {
        entity.insert("docs".into(), json!([docs]));
    }
    if let Some(coordinates) = coordinates {
        entity.insert("coordinates".into(), json!(coordinates));
    }
    Some((name, Value::Object(entity)))
}

fn content_roots(module: &Value) -> (Vec<Value>, bool) {
    let mut has_sources = false;
    let roots = module["contentRoots"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|root| {
            let path = url_of(&root["path"])?;
            let source_roots: Vec<Value> = root["sourceRoots"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|folder| {
                    folder["path"]
                        .as_str()
                        .is_some_and(|p| Path::new(p).is_dir())
                })
                .filter_map(|folder| {
                    let mut entry =
                        json!({ "path": url_of(&folder["path"])?, "kind": folder["kind"] });
                    if folder["generated"] == true {
                        entry["generated"] = json!(true);
                    }
                    Some(entry)
                })
                .collect();
            has_sources |= !source_roots.is_empty();
            let excluded: Vec<String> = root["excluded"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(url_of)
                .collect();
            Some(json!({ "path": path, "sourceRoots": source_roots, "excluded": excluded }))
        })
        .collect();
    (roots, has_sources)
}

/// The project model of what Gradle answered.
pub fn model(answer: &Value) -> Value {
    let mut libraries: BTreeMap<String, Value> = BTreeMap::new();
    let mut modules = Vec::new();
    let project_level = answer["languageLevel"].as_str();
    for module in answer["modules"].as_array().into_iter().flatten() {
        let Some(name) = module["name"].as_str() else {
            continue;
        };
        // Targets in the order first met, with their merged scopes.
        let mut order: Vec<(String, String)> = Vec::new();
        let mut scopes: BTreeMap<(String, String), &'static str> = BTreeMap::new();
        for dependency in module["dependencies"].as_array().into_iter().flatten() {
            let scope = dependency["scope"].as_str().unwrap_or("COMPILE");
            let target = match dependency["kind"].as_str() {
                Some("module") => match dependency["name"].as_str() {
                    Some(target) if target != name => ("module".to_string(), target.to_string()),
                    _ => continue,
                },
                Some("library") => {
                    let Some((library_name, entity)) = library(dependency) else {
                        continue;
                    };
                    libraries.entry(library_name.clone()).or_insert(entity);
                    ("library".to_string(), library_name)
                }
                _ => continue,
            };
            let merged = merge(scopes.get(&target).copied(), scope);
            if scopes.insert(target.clone(), merged).is_none() {
                order.push(target);
            }
        }
        let mut dependencies = vec![json!({ "target": { "kind": "sdk" }, "scope": "compile" })];
        for target in order {
            let scope = scopes[&target];
            dependencies.push(json!({
                "target": { "kind": target.0, "name": target.1 },
                "scope": scope,
            }));
        }
        let (roots, has_sources) = content_roots(module);
        let dir = module["dir"].as_str().map(PathBuf::from);
        let build = module["buildDir"]
            .as_str()
            .map(PathBuf::from)
            .or_else(|| dir.as_ref().map(|dir| dir.join("build")));
        let mut properties = json!({
            "gradle": { "path": module["path"], "dir": module["dir"] },
        });
        let level = module["languageLevel"].as_str().or(project_level);
        if let Some(level) = level {
            properties["java"] = json!({ "languageLevel": level });
        }
        if has_sources && let Some(build) = build {
            let java = &mut properties["java"];
            java["output"] = json!(file_url(&build.join("classes/java/main")));
            java["testOutput"] = json!(file_url(&build.join("classes/java/test")));
            // The Kotlin plugin has a folder of its own beside Java's.
            java["kotlinOutput"] = json!(file_url(&build.join("classes/kotlin/main")));
            java["testKotlinOutput"] = json!(file_url(&build.join("classes/kotlin/test")));
            java["resourceOutput"] = json!(file_url(&build.join("resources/main")));
            java["testResourceOutput"] = json!(file_url(&build.join("resources/test")));
        }
        modules.push(json!({
            "name": name,
            "kind": if has_sources { "java" } else { "gradle-aggregator" },
            "contentRoots": roots,
            "dependencies": dependencies,
            "properties": properties,
        }));
    }
    json!({ "modules": modules, "libraries": libraries.into_values().collect::<Vec<_>>() })
}

/// The model of the build at `root` before Gradle answered: one module, with the conventional
/// source folders that are there.
pub fn fallback(root: &Path) -> Value {
    let name = root.file_name().map_or_else(
        || "project".to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    let roots: Vec<Value> = [
        ("src/main/java", "main"),
        ("src/main/kotlin", "main"),
        ("src/test/java", "test"),
        ("src/test/kotlin", "test"),
        ("src/main/resources", "resources"),
        ("src/test/resources", "test-resources"),
    ]
    .iter()
    .map(|(folder, kind)| (root.join(folder), *kind))
    .filter(|(path, _)| path.is_dir())
    .map(|(path, kind)| json!({ "path": file_url(&path), "kind": kind }))
    .collect();
    let kind = if roots.is_empty() {
        "gradle-aggregator"
    } else {
        "java"
    };
    json!({
        "modules": [{
            "name": name,
            "kind": kind,
            "contentRoots": [{
                "path": file_url(root),
                "sourceRoots": roots,
                "excluded": [file_url(&root.join("build")), file_url(&root.join(".gradle"))],
            }],
            "dependencies": [{ "target": { "kind": "sdk" }, "scope": "compile" }],
            "properties": { "gradle": { "path": ":", "dir": root } },
        }],
        "libraries": [],
    })
}

/// The build files of the build at `root` whose content decides the model, in a stable order:
/// those of [`BUILD_FILES`] in every folder that is not output, the version catalogs and the
/// wrapper's properties.
pub fn build_files(root: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
        if depth > 12 {
            return;
        }
        let Ok(listing) = std::fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<_> = listing.flatten().collect();
        entries.sort_by_key(std::fs::DirEntry::file_name);
        for entry in entries {
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = entry.path();
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => {
                    let skipped = name.starts_with('.')
                        || matches!(
                            name.as_str(),
                            "build" | "out" | "node_modules" | "target" | "src"
                        );
                    if !skipped {
                        walk(&path, depth + 1, out);
                    }
                }
                Ok(kind) if kind.is_file() => {
                    let catalog = name.ends_with(".versions.toml")
                        && dir.file_name().is_some_and(|d| d == "gradle");
                    if BUILD_FILES.contains(&name.as_str())
                        || catalog
                        || name == "gradle-wrapper.properties"
                    {
                        out.push(path);
                    }
                }
                _ => {}
            }
        }
    }
    let mut files = Vec::new();
    walk(root, 0, &mut files);
    files
}

/// The folders of the Gradle builds of `project`: the project itself when it is one, else the
/// builds in the folders below it, as `nested` allows (see [`project_roots`]).
pub fn build_roots(project: &Path, nested: Nested) -> Vec<PathBuf> {
    project_roots(project, nested, is_build)
}

/// The project models of several builds, as one: their modules, and their libraries once each.
pub fn merge_models(models: &[Value]) -> Value {
    let mut modules = Vec::new();
    let mut libraries: BTreeMap<String, Value> = BTreeMap::new();
    for model in models {
        modules.extend(model["modules"].as_array().cloned().unwrap_or_default());
        for library in model["libraries"].as_array().into_iter().flatten() {
            if let Some(name) = library["name"].as_str() {
                libraries
                    .entry(name.to_string())
                    .or_insert_with(|| library.clone());
            }
        }
    }
    json!({ "modules": modules, "libraries": libraries.into_values().collect::<Vec<_>>() })
}

/// Whether `root` holds a Gradle build.
pub fn is_build(root: &Path) -> bool {
    BUILD_FILES[..4]
        .iter()
        .any(|name| root.join(name).is_file())
}

#[cfg(test)]
#[path = "import_test.rs"]
mod tests;
