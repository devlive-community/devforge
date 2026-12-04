//! Building new project snapshots and describing what changed.
//!
//! Snapshots are immutable. A [`ProjectBuilder`] starts from a snapshot, applies changes and
//! produces the next snapshot plus a [`ProjectDiff`]. Entities that end up equal to their
//! previous version keep the previous `Arc`, so consumers can skip them by pointer comparison
//! and caches keyed on them stay valid.

use std::collections::BTreeMap;
use std::sync::Arc;

use devforge_base::{Error, Result};
use serde::{Deserialize, Serialize};

use crate::model::{EntitySource, Library, Module, Project, SdkRef};

/// Names of entities that changed between two snapshots, each list sorted.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectDiff {
    pub added_modules: Vec<String>,
    pub removed_modules: Vec<String>,
    pub changed_modules: Vec<String>,
    pub added_libraries: Vec<String>,
    pub removed_libraries: Vec<String>,
    pub changed_libraries: Vec<String>,
    pub sdk_changed: bool,
}

impl ProjectDiff {
    pub fn between(old: &Project, new: &Project) -> Self {
        let (added_modules, removed_modules, changed_modules) =
            diff_maps(&old.modules, &new.modules);
        let (added_libraries, removed_libraries, changed_libraries) =
            diff_maps(&old.libraries, &new.libraries);
        Self {
            added_modules,
            removed_modules,
            changed_modules,
            added_libraries,
            removed_libraries,
            changed_libraries,
            sdk_changed: old.sdk != new.sdk,
        }
    }

    pub fn is_empty(&self) -> bool {
        self == &Self::default()
    }
}

fn diff_maps<T: PartialEq>(
    old: &BTreeMap<String, Arc<T>>,
    new: &BTreeMap<String, Arc<T>>,
) -> (Vec<String>, Vec<String>, Vec<String>) {
    let added = new
        .keys()
        .filter(|k| !old.contains_key(*k))
        .cloned()
        .collect();
    let removed = old
        .keys()
        .filter(|k| !new.contains_key(*k))
        .cloned()
        .collect();
    let changed = new
        .iter()
        .filter(|(name, entity)| {
            old.get(*name)
                .is_some_and(|previous| !Arc::ptr_eq(previous, entity) && previous != *entity)
        })
        .map(|(name, _)| name.clone())
        .collect();
    (added, removed, changed)
}

/// Accumulates changes on top of a snapshot.
#[derive(Debug, Clone)]
pub struct ProjectBuilder {
    base: Project,
    next: Project,
}

impl ProjectBuilder {
    pub fn new(base: &Project) -> Self {
        Self {
            base: base.clone(),
            next: base.clone(),
        }
    }

    pub fn set_sdk(&mut self, sdk: Option<SdkRef>) -> &mut Self {
        self.next.sdk = sdk;
        self
    }

    /// Inserts or replaces a module, keeping the previous `Arc` when nothing changed.
    pub fn put_module(&mut self, module: Module) -> &mut Self {
        let entry = match self.base.modules.get(&module.name) {
            Some(previous) if **previous == module => Arc::clone(previous),
            _ => Arc::new(module),
        };
        self.next.modules.insert(entry.name.clone(), entry);
        self
    }

    pub fn remove_module(&mut self, name: &str) -> &mut Self {
        self.next.modules.remove(name);
        self
    }

    /// Inserts or replaces a library, keeping the previous `Arc` when nothing changed.
    pub fn put_library(&mut self, library: Library) -> &mut Self {
        let entry = match self.base.libraries.get(&library.name) {
            Some(previous) if **previous == library => Arc::clone(previous),
            _ => Arc::new(library),
        };
        self.next.libraries.insert(entry.name.clone(), entry);
        self
    }

    pub fn remove_library(&mut self, name: &str) -> &mut Self {
        self.next.libraries.remove(name);
        self
    }

    /// Removes every module and library produced by `source`.
    pub fn remove_source(&mut self, source: &EntitySource) -> &mut Self {
        self.next
            .modules
            .retain(|_, module| &module.source != source);
        self.next
            .libraries
            .retain(|_, library| &library.source != source);
        self
    }

    /// Replaces everything produced by `source` with a fresh import result.
    ///
    /// Fails with `workspace.entity.conflict` when a new entity has the name of an entity owned
    /// by a different source; the builder is left unchanged in that case.
    pub fn replace_source(
        &mut self,
        source: &EntitySource,
        modules: Vec<Module>,
        libraries: Vec<Library>,
    ) -> Result<&mut Self> {
        let conflict = |kind: &str, name: &str, owner: &EntitySource| {
            Error::new("workspace.entity.conflict")
                .with("kind", kind)
                .with("name", name)
                .with("source", &*source.0)
                .with("owner", &*owner.0)
        };
        for module in &modules {
            if let Some(existing) = self.next.modules.get(&module.name)
                && &existing.source != source
            {
                return Err(conflict("module", &module.name, &existing.source));
            }
        }
        for library in &libraries {
            if let Some(existing) = self.next.libraries.get(&library.name)
                && &existing.source != source
            {
                return Err(conflict("library", &library.name, &existing.source));
            }
        }
        self.remove_source(source);
        for mut module in modules {
            module.source = source.clone();
            self.put_module(module);
        }
        for mut library in libraries {
            library.source = source.clone();
            self.put_library(library);
        }
        Ok(self)
    }

    /// The next snapshot and its difference from the starting snapshot.
    pub fn build(self) -> (Project, ProjectDiff) {
        let diff = ProjectDiff::between(&self.base, &self.next);
        (self.next, diff)
    }
}

#[cfg(test)]
#[path = "builder_test.rs"]
mod tests;
