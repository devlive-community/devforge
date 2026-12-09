//! POM files read without running Maven: each POM as written ([`Pom`]), and the values a
//! module ends up with once its parents, properties and managed dependencies are applied
//! ([`Effective`]). Parents and imported BOMs are looked for in the project, then in the local
//! repository; whatever is not found is left out, for the full import to settle.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::xml::{self, Element};

/// How many parents (and nested `${…}` references, and BOM imports) are followed at most.
const MAX_DEPTH: usize = 12;

/// `groupId:artifactId:version` of a parent or a dependency, as written.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Coordinates {
    pub group: String,
    pub artifact: String,
    pub version: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Parent {
    pub coordinates: Coordinates,
    /// `None` when the POM says the parent is not in the project (`<relativePath/>`).
    pub relative_path: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Dependency {
    pub group: String,
    pub artifact: String,
    pub version: String,
    pub scope: String,
    /// `jar` unless the POM says otherwise.
    pub kind: String,
    pub classifier: String,
    pub optional: bool,
}

impl Dependency {
    fn read(element: &Element) -> Self {
        let text = |name: &str| element.text_at(&[name]).unwrap_or_default().to_string();
        Self {
            group: text("groupId"),
            artifact: text("artifactId"),
            version: text("version"),
            scope: text("scope"),
            kind: text("type"),
            classifier: text("classifier"),
            optional: element.text_at(&["optional"]) == Some("true"),
        }
    }

    /// What identifies it in a list of dependencies.
    pub fn key(&self) -> (String, String, String, String) {
        let kind = if self.kind.is_empty() {
            "jar"
        } else {
            &self.kind
        };
        (
            self.group.clone(),
            self.artifact.clone(),
            kind.to_string(),
            self.classifier.clone(),
        )
    }
}

/// The build section's folders, as written.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Build {
    pub directory: Option<String>,
    pub output_directory: Option<String>,
    pub test_output_directory: Option<String>,
    pub source_directory: Option<String>,
    pub test_source_directory: Option<String>,
    pub resources: Vec<String>,
    pub test_resources: Vec<String>,
}

/// One POM as written.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pom {
    /// The POM file.
    pub file: PathBuf,
    pub parent: Option<Parent>,
    pub group: Option<String>,
    pub artifact: String,
    pub version: Option<String>,
    pub packaging: Option<String>,
    pub name: Option<String>,
    pub properties: BTreeMap<String, String>,
    /// `<modules>`, and those of profiles active by default.
    pub modules: Vec<String>,
    pub dependencies: Vec<Dependency>,
    pub managed: Vec<Dependency>,
    pub build: Build,
    /// The compiler plugin's `release`, `source` and `target`, from the build or its
    /// plugin management.
    pub compiler: BTreeMap<String, String>,
}

fn texts(element: Option<&Element>, name: &str) -> Vec<String> {
    element
        .map(|e| e.children(name).map(|c| c.text.clone()).collect())
        .unwrap_or_default()
}

fn compiler_settings(project: &Element) -> BTreeMap<String, String> {
    let mut found = BTreeMap::new();
    let plugin_lists = [
        project.at(&["build", "pluginManagement", "plugins"]),
        project.at(&["build", "plugins"]),
    ];
    for plugins in plugin_lists.into_iter().flatten() {
        for plugin in plugins.children("plugin") {
            if plugin.text_at(&["artifactId"]) != Some("maven-compiler-plugin") {
                continue;
            }
            let Some(configuration) = plugin.child("configuration") else {
                continue;
            };
            for key in ["release", "source", "target"] {
                if let Some(value) = configuration.text_at(&[key]) {
                    found.insert(key.to_string(), value.to_string());
                }
            }
        }
    }
    found
}

impl Pom {
    /// Reads the POM in `file`; `None` if it is not there or has no `<project>`.
    pub fn read(file: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(file).ok()?;
        Self::parse(file, &text)
    }

    pub fn parse(file: &Path, text: &str) -> Option<Self> {
        let project = xml::parse(text).filter(|root| root.name == "project")?;
        let text = |path: &[&str]| project.text_at(path).map(str::to_string);
        let parent = project.child("parent").map(|parent| Parent {
            coordinates: Coordinates {
                group: parent.text_at(&["groupId"]).unwrap_or_default().into(),
                artifact: parent.text_at(&["artifactId"]).unwrap_or_default().into(),
                version: parent.text_at(&["version"]).unwrap_or_default().into(),
            },
            relative_path: match parent.child("relativePath") {
                None => Some("../pom.xml".into()),
                Some(path) if path.text.is_empty() => None,
                Some(path) => Some(path.text.clone()),
            },
        });
        let mut modules = texts(project.child("modules"), "module");
        if let Some(profiles) = project.child("profiles") {
            for profile in profiles.children("profile") {
                if profile.text_at(&["activation", "activeByDefault"]) == Some("true") {
                    modules.extend(texts(profile.child("modules"), "module"));
                }
            }
        }
        let resources = |list: &str, item: &str| -> Vec<String> {
            project
                .at(&["build", list])
                .map(|r| {
                    r.children(item)
                        .filter_map(|e| e.text_at(&["directory"]).map(str::to_string))
                        .collect()
                })
                .unwrap_or_default()
        };
        let dependencies = |element: Option<&Element>| -> Vec<Dependency> {
            element
                .map(|list| list.children("dependency").map(Dependency::read).collect())
                .unwrap_or_default()
        };
        Some(Self {
            file: file.to_path_buf(),
            parent,
            group: text(&["groupId"]),
            artifact: text(&["artifactId"]).unwrap_or_default(),
            version: text(&["version"]),
            packaging: text(&["packaging"]),
            name: text(&["name"]),
            properties: project
                .child("properties")
                .map(|p| {
                    p.children
                        .iter()
                        .map(|e| (e.name.clone(), e.text.clone()))
                        .collect()
                })
                .unwrap_or_default(),
            modules,
            dependencies: dependencies(project.child("dependencies")),
            managed: dependencies(project.at(&["dependencyManagement", "dependencies"])),
            build: Build {
                directory: text(&["build", "directory"]),
                output_directory: text(&["build", "outputDirectory"]),
                test_output_directory: text(&["build", "testOutputDirectory"]),
                source_directory: text(&["build", "sourceDirectory"]),
                test_source_directory: text(&["build", "testSourceDirectory"]),
                resources: resources("resources", "resource"),
                test_resources: resources("testResources", "testResource"),
            },
            compiler: compiler_settings(&project),
        })
    }

    pub fn dir(&self) -> &Path {
        self.file.parent().unwrap_or_else(|| Path::new("."))
    }
}

/// Where POMs are looked for: the project's own (by file), then the local repository.
pub trait Poms {
    /// The POM in `file`.
    fn file(&mut self, file: &Path) -> Option<Pom>;
    /// The POM of `group:artifact:version` in the local repository.
    fn repository(&mut self, coordinates: &Coordinates) -> Option<Pom>;
}

/// The path of an artifact in the local repository at `repository`.
pub fn repository_path(
    repository: &Path,
    group: &str,
    artifact: &str,
    version: &str,
    classifier: &str,
    extension: &str,
) -> PathBuf {
    let mut path = repository.to_path_buf();
    for part in group.split('.') {
        path.push(part);
    }
    path.push(artifact);
    path.push(version);
    let suffix = if classifier.is_empty() {
        String::new()
    } else {
        format!("-{classifier}")
    };
    path.push(format!("{artifact}-{version}{suffix}.{extension}"));
    path
}

/// POMs from disk, the local repository at `repository`.
#[derive(Debug, Default)]
pub struct DiskPoms {
    pub repository: Option<PathBuf>,
    cache: BTreeMap<PathBuf, Option<Pom>>,
}

impl DiskPoms {
    pub fn new(repository: Option<PathBuf>) -> Self {
        Self {
            repository,
            cache: BTreeMap::new(),
        }
    }
}

impl Poms for DiskPoms {
    fn file(&mut self, file: &Path) -> Option<Pom> {
        self.cache
            .entry(file.to_path_buf())
            .or_insert_with(|| Pom::read(file))
            .clone()
    }

    fn repository(&mut self, coordinates: &Coordinates) -> Option<Pom> {
        let repository = self.repository.clone()?;
        if coordinates.version.is_empty() || coordinates.version.contains("${") {
            return None;
        }
        let file = repository_path(
            &repository,
            &coordinates.group,
            &coordinates.artifact,
            &coordinates.version,
            "",
            "pom",
        );
        self.file(&file)
    }
}

/// A module's values with its parents, properties and managed dependencies applied.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Effective {
    pub group: String,
    pub artifact: String,
    pub version: String,
    pub packaging: String,
    pub name: Option<String>,
    pub properties: BTreeMap<String, String>,
    pub dependencies: Vec<Dependency>,
    pub build: Build,
    pub compiler: BTreeMap<String, String>,
    /// The parents found, nearest first, as `group:artifact:version`.
    pub parents: Vec<String>,
}

/// The parent of `pom`: in the project at its relative path when it is the one named, else
/// in the local repository.
fn parent_of(pom: &Pom, poms: &mut dyn Poms) -> Option<Pom> {
    let parent = pom.parent.as_ref()?;
    if let Some(relative) = &parent.relative_path {
        let mut file = pom.dir().join(relative);
        if file.is_dir() || !relative.ends_with(".xml") {
            file = file.join("pom.xml");
        }
        if let Some(found) = poms.file(&file)
            && found.artifact == parent.coordinates.artifact
        {
            return Some(found);
        }
    }
    poms.repository(&parent.coordinates)
}

/// Replaces `${name}` references in `text` with `properties`, leaving unknown ones.
pub fn interpolate(text: &str, properties: &BTreeMap<String, String>) -> String {
    let mut current = text.to_string();
    for _ in 0..MAX_DEPTH {
        if !current.contains("${") {
            break;
        }
        let mut out = String::with_capacity(current.len());
        let mut rest = current.as_str();
        let mut changed = false;
        while let Some(start) = rest.find("${") {
            out.push_str(&rest[..start]);
            let tail = &rest[start + 2..];
            let Some(end) = tail.find('}') else {
                out.push_str(&rest[start..]);
                rest = "";
                break;
            };
            let name = &tail[..end];
            match properties.get(name) {
                Some(value) => {
                    out.push_str(value);
                    changed = true;
                }
                None => {
                    out.push_str("${");
                    out.push_str(name);
                    out.push('}');
                }
            }
            rest = &tail[end + 1..];
        }
        out.push_str(rest);
        current = out;
        if !changed {
            break;
        }
    }
    current
}

fn interpolate_dependency(
    dependency: &Dependency,
    properties: &BTreeMap<String, String>,
) -> Dependency {
    let i = |text: &str| interpolate(text, properties);
    Dependency {
        group: i(&dependency.group),
        artifact: i(&dependency.artifact),
        version: i(&dependency.version),
        scope: i(&dependency.scope),
        kind: i(&dependency.kind),
        classifier: i(&dependency.classifier),
        optional: dependency.optional,
    }
}

/// The effective values of `pom`.
pub fn effective(pom: &Pom, poms: &mut dyn Poms) -> Effective {
    let chain = chain_of(pom, poms);
    let first = |get: &dyn Fn(&Pom) -> Option<String>| chain.iter().find_map(get);
    let group = first(&|p| {
        p.group
            .clone()
            .or_else(|| p.parent.as_ref().map(|x| x.coordinates.group.clone()))
    })
    .unwrap_or_default();
    let version = first(&|p| {
        p.version
            .clone()
            .or_else(|| p.parent.as_ref().map(|x| x.coordinates.version.clone()))
    })
    .unwrap_or_default();
    let packaging = pom.packaging.clone().unwrap_or_else(|| "jar".into());

    // Properties: the farthest parent first, so nearer ones win.
    let mut properties = properties_of(&chain);
    let dir = pom.dir().display().to_string();
    let builtins = [
        ("project.groupId", group.clone()),
        ("project.artifactId", pom.artifact.clone()),
        ("project.version", version.clone()),
        ("project.packaging", packaging.clone()),
        ("project.basedir", dir.clone()),
        ("basedir", dir),
        ("pom.groupId", group.clone()),
        ("pom.artifactId", pom.artifact.clone()),
        ("pom.version", version.clone()),
    ];
    for (key, value) in builtins {
        properties.insert(key.to_string(), value);
    }
    if let Some(parent) = &pom.parent {
        properties.insert(
            "project.parent.groupId".into(),
            parent.coordinates.group.clone(),
        );
        properties.insert(
            "project.parent.version".into(),
            parent.coordinates.version.clone(),
        );
    }

    // Managed dependencies: nearer POMs win, and imported BOMs only fill in what the POMs and
    // their parents leave out.
    let mut managed: BTreeMap<(String, String, String, String), Dependency> = BTreeMap::new();
    add_managed(&chain, &properties, poms, &mut managed, 0);

    // Dependencies: inherited ones first, a nearer POM's replacing the same one.
    let mut dependencies: Vec<Dependency> = Vec::new();
    for p in chain.iter().rev() {
        for written in &p.dependencies {
            let mut dependency = interpolate_dependency(written, &properties);
            if let Some(managed) = managed.get(&dependency.key()) {
                if dependency.version.is_empty() {
                    dependency.version = managed.version.clone();
                }
                if dependency.scope.is_empty() {
                    dependency.scope = managed.scope.clone();
                }
            }
            if dependency.scope.is_empty() {
                dependency.scope = "compile".into();
            }
            match dependencies
                .iter_mut()
                .find(|d| d.key() == dependency.key())
            {
                Some(existing) => *existing = dependency,
                None => dependencies.push(dependency),
            }
        }
    }

    let nearest = |get: &dyn Fn(&Build) -> Option<String>| {
        chain
            .iter()
            .find_map(|p| get(&p.build))
            .map(|v| interpolate(&v, &properties))
    };
    let lists = |get: &dyn Fn(&Build) -> &Vec<String>| {
        chain
            .iter()
            .map(|p| get(&p.build))
            .find(|list| !list.is_empty())
            .map(|list| list.iter().map(|v| interpolate(v, &properties)).collect())
            .unwrap_or_default()
    };
    let build = Build {
        directory: nearest(&|b| b.directory.clone()),
        output_directory: nearest(&|b| b.output_directory.clone()),
        test_output_directory: nearest(&|b| b.test_output_directory.clone()),
        source_directory: nearest(&|b| b.source_directory.clone()),
        test_source_directory: nearest(&|b| b.test_source_directory.clone()),
        resources: lists(&|b| &b.resources),
        test_resources: lists(&|b| &b.test_resources),
    };
    let mut compiler = BTreeMap::new();
    for p in chain.iter().rev() {
        for (key, value) in &p.compiler {
            compiler.insert(key.clone(), interpolate(value, &properties));
        }
    }
    Effective {
        group,
        artifact: pom.artifact.clone(),
        version,
        packaging,
        name: pom.name.clone(),
        parents: chain[1..]
            .iter()
            .map(|p| {
                format!(
                    "{}:{}:{}",
                    p.group
                        .clone()
                        .or_else(|| p.parent.as_ref().map(|x| x.coordinates.group.clone()))
                        .unwrap_or_default(),
                    p.artifact,
                    p.version
                        .clone()
                        .or_else(|| p.parent.as_ref().map(|x| x.coordinates.version.clone()))
                        .unwrap_or_default()
                )
            })
            .collect(),
        properties,
        dependencies,
        build,
        compiler,
    }
}

fn add_managed(
    chain: &[Pom],
    properties: &BTreeMap<String, String>,
    poms: &mut dyn Poms,
    managed: &mut BTreeMap<(String, String, String, String), Dependency>,
    depth: usize,
) {
    let mut imports = Vec::new();
    for pom in chain {
        for written in &pom.managed {
            let dependency = interpolate_dependency(written, properties);
            if dependency.scope == "import" && dependency.kind == "pom" {
                imports.push(dependency);
                continue;
            }
            managed.entry(dependency.key()).or_insert(dependency);
        }
    }
    if depth >= MAX_DEPTH {
        return;
    }
    for bom in imports {
        let coordinates = Coordinates {
            group: bom.group,
            artifact: bom.artifact,
            version: bom.version,
        };
        let Some(found) = poms.repository(&coordinates) else {
            continue;
        };
        // A BOM resolves with its own properties and parents.
        let bom_chain = chain_of(&found, poms);
        let bom_properties = properties_of(&bom_chain);
        add_managed(&bom_chain, &bom_properties, poms, managed, depth + 1);
    }
}

/// `pom` and the parents found for it, nearest first.
fn chain_of(pom: &Pom, poms: &mut dyn Poms) -> Vec<Pom> {
    let mut chain = vec![pom.clone()];
    while chain.len() <= MAX_DEPTH {
        let Some(parent) = parent_of(chain.last().expect("not empty"), poms) else {
            break;
        };
        if chain.iter().any(|p| p.file == parent.file) {
            break;
        }
        chain.push(parent);
    }
    chain
}

/// The properties of a chain, nearer POMs winning, with the project's version.
fn properties_of(chain: &[Pom]) -> BTreeMap<String, String> {
    let mut properties = BTreeMap::new();
    for p in chain.iter().rev() {
        properties.extend(p.properties.clone());
    }
    let version = chain
        .iter()
        .find_map(|p| {
            p.version
                .clone()
                .or_else(|| p.parent.as_ref().map(|x| x.coordinates.version.clone()))
        })
        .unwrap_or_default();
    properties.insert("project.version".into(), version);
    properties
}

#[cfg(test)]
#[path = "pom_test.rs"]
mod tests;
