//! Entities of the project model.

use std::collections::BTreeMap;
use std::sync::Arc;

use devforge_base::{Error, ProjectId};
use devforge_vfs::VfsPath;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Who produced an entity, e.g. `maven`, `gradle` or `manual`. Re-importing replaces exactly
/// the entities of one source, and unloading a plugin removes the entities it created.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct EntitySource(pub String);

impl EntitySource {
    pub fn new(source: impl Into<String>) -> Self {
        Self(source.into())
    }

    pub fn manual() -> Self {
        Self::new("manual")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SourceRootKind {
    Main,
    Test,
    Resources,
    TestResources,
}

impl SourceRootKind {
    pub fn is_test(self) -> bool {
        matches!(self, Self::Test | Self::TestResources)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceRoot {
    pub path: VfsPath,
    pub kind: SourceRootKind,
    /// Package of the root directory, e.g. `com.example` when sources start below it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub package_prefix: String,
    /// Produced by a build step (annotation processors, code generators).
    #[serde(default)]
    pub generated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContentRoot {
    pub path: VfsPath,
    #[serde(default)]
    pub source_roots: Vec<SourceRoot>,
    /// Directories that are neither watched nor indexed (build output and similar).
    #[serde(default)]
    pub excluded: Vec<VfsPath>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DependencyScope {
    Compile,
    Provided,
    Runtime,
    Test,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind", content = "name")]
pub enum DependencyTarget {
    Module(String),
    Library(String),
    /// The module's SDK (its own or the project default).
    Sdk,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Dependency {
    pub target: DependencyTarget,
    pub scope: DependencyScope,
    /// Visible to modules that depend on this module.
    #[serde(default)]
    pub exported: bool,
}

/// A reference to a toolchain registered with the toolchain manager.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SdkRef {
    /// Toolchain kind, e.g. `jdk`.
    pub kind: String,
    /// Toolchain id or user-visible name.
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Library {
    /// Unique within the project, e.g. `maven:org.slf4j:slf4j-api:2.0.16`.
    pub name: String,
    pub source: EntitySource,
    #[serde(default)]
    pub classes: Vec<VfsPath>,
    #[serde(default)]
    pub sources: Vec<VfsPath>,
    #[serde(default)]
    pub docs: Vec<VfsPath>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coordinates: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Module {
    /// Unique within the project and stable across re-imports.
    pub name: String,
    pub source: EntitySource,
    /// Plugin-defined kind, e.g. `java`.
    pub kind: String,
    #[serde(default)]
    pub content_roots: Vec<ContentRoot>,
    #[serde(default)]
    pub dependencies: Vec<Dependency>,
    /// `None` inherits the project SDK.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sdk: Option<SdkRef>,
    /// Plugin-owned settings keyed by namespace, e.g. `java` → `{ "languageLevel": "21" }`.
    #[serde(default)]
    pub properties: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: ProjectId,
    pub name: String,
    pub root: VfsPath,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sdk: Option<SdkRef>,
    #[serde(default)]
    pub modules: BTreeMap<String, Arc<Module>>,
    #[serde(default)]
    pub libraries: BTreeMap<String, Arc<Library>>,
}

impl Project {
    pub fn new(id: ProjectId, name: impl Into<String>, root: VfsPath) -> Self {
        Self {
            id,
            name: name.into(),
            root,
            sdk: None,
            modules: BTreeMap::new(),
            libraries: BTreeMap::new(),
        }
    }

    /// The SDK a module compiles against.
    pub fn sdk_of<'a>(&'a self, module: &'a Module) -> Option<&'a SdkRef> {
        module.sdk.as_ref().or(self.sdk.as_ref())
    }

    /// The module owning `path` and the source root containing it, choosing the innermost
    /// content root when roots are nested. Excluded directories belong to no module.
    pub fn locate(&self, path: &VfsPath) -> Option<(&Module, Option<&SourceRoot>)> {
        let mut best: Option<(&Module, &ContentRoot)> = None;
        for module in self.modules.values() {
            for root in &module.content_roots {
                let deeper = best
                    .is_none_or(|(_, current)| root.path.path().len() > current.path.path().len());
                if path.starts_with(&root.path) && deeper {
                    best = Some((module, root));
                }
            }
        }
        let (module, root) = best?;
        if root
            .excluded
            .iter()
            .any(|excluded| path.starts_with(excluded))
        {
            return None;
        }
        let source_root = root
            .source_roots
            .iter()
            .filter(|source| path.starts_with(&source.path))
            .max_by_key(|source| source.path.path().len());
        Some((module, source_root))
    }

    /// Consistency problems, each as an error code with parameters. An empty list means the
    /// model is consistent.
    pub fn validate(&self) -> Vec<Error> {
        let mut problems = Vec::new();
        let mut seen_source_roots: BTreeMap<&VfsPath, &str> = BTreeMap::new();
        for module in self.modules.values() {
            for dependency in &module.dependencies {
                match &dependency.target {
                    DependencyTarget::Module(name) if name == &module.name => problems.push(
                        Error::new("workspace.dependency.self").with("module", &*module.name),
                    ),
                    DependencyTarget::Module(name) if !self.modules.contains_key(name) => {
                        problems.push(unresolved(module, "module", name));
                    }
                    DependencyTarget::Library(name) if !self.libraries.contains_key(name) => {
                        problems.push(unresolved(module, "library", name));
                    }
                    _ => {}
                }
            }
            for content in &module.content_roots {
                for source in &content.source_roots {
                    if !source.path.starts_with(&content.path) {
                        problems.push(
                            Error::new("workspace.source-root.outside-content-root")
                                .with("module", &*module.name)
                                .with("path", source.path.to_string()),
                        );
                    }
                    if let Some(other) = seen_source_roots.insert(&source.path, &module.name) {
                        problems.push(
                            Error::new("workspace.source-root.duplicate")
                                .with("path", source.path.to_string())
                                .with("modules", vec![other, module.name.as_str()]),
                        );
                    }
                }
            }
        }
        problems
    }
}

fn unresolved(module: &Module, kind: &str, name: &str) -> Error {
    Error::new("workspace.dependency.unresolved")
        .with("module", &*module.name)
        .with("kind", kind)
        .with("target", name)
}

#[cfg(test)]
#[path = "model_test.rs"]
mod tests;
