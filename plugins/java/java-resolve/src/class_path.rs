//! The classes a file sees.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use devforge_java_stubs::{FileStub, TypeStub};

/// The classes and packages a file sees. Classes are named by binary name: the package,
/// then the class with its outer classes separated by `$` (`java.util.Map$Entry`).
pub trait ClassPath {
    /// Whether the class `binary` exists.
    fn has_class(&self, binary: &str) -> bool;

    /// Whether the package `name` (dotted) has classes, or packages under it.
    fn has_package(&self, name: &str) -> bool;

    /// The packages module `module` exports to everyone, for `import module`.
    fn module_packages(&self, module: &str) -> Vec<String> {
        let _ = module;
        Vec::new()
    }
}

/// Classes kept in memory.
#[derive(Debug, Clone, Default)]
pub struct ClassSet {
    classes: HashSet<String>,
    packages: HashSet<String>,
    modules: BTreeMap<String, BTreeSet<String>>,
}

impl ClassSet {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds the class `binary` and its package (and those above it).
    pub fn add_class(&mut self, binary: &str) {
        if let Some((package, _)) = binary.rsplit_once('.') {
            let mut name = package;
            loop {
                if !self.packages.insert(name.to_string()) {
                    break;
                }
                match name.rsplit_once('.') {
                    Some((parent, _)) => name = parent,
                    None => break,
                }
            }
        }
        self.classes.insert(binary.to_string());
    }

    /// Adds the classes a stub declares, member classes too.
    pub fn add_stub(&mut self, stub: &FileStub) {
        fn walk(set: &mut ClassSet, prefix: &str, separator: char, types: &[TypeStub]) {
            for ty in types {
                let name = if prefix.is_empty() {
                    ty.name.clone()
                } else {
                    format!("{prefix}{separator}{}", ty.name)
                };
                set.add_class(&name);
                walk(set, &name, '$', &ty.types);
            }
        }
        let package = stub.package.clone().unwrap_or_default();
        walk(self, &package, '.', &stub.types);
        if let Some(module) = &stub.module {
            let exported = self.modules.entry(module.name.clone()).or_default();
            exported.extend(
                module
                    .exports
                    .iter()
                    .filter(|e| e.to.is_empty())
                    .map(|e| e.package.clone()),
            );
        }
    }

    /// Says module `module` exports `package` to everyone.
    pub fn add_export(&mut self, module: &str, package: &str) {
        self.modules
            .entry(module.to_string())
            .or_default()
            .insert(package.to_string());
    }
}

impl ClassPath for ClassSet {
    fn has_class(&self, binary: &str) -> bool {
        self.classes.contains(binary)
    }

    fn has_package(&self, name: &str) -> bool {
        self.packages.contains(name)
    }

    fn module_packages(&self, module: &str) -> Vec<String> {
        self.modules
            .get(module)
            .map(|packages| packages.iter().cloned().collect())
            .unwrap_or_default()
    }
}

#[cfg(test)]
#[path = "class_path_test.rs"]
mod tests;
