//! Module readability and access control (JLS 7.7, 6.6): which modules a module reads, which
//! packages it sees, and which types and members code in a class may use.
//!
//! A module reads itself, `java.base`, the modules it requires, and those they require
//! `transitive`, on and on; the unnamed module and automatic modules read every module. A
//! package is visible to a module that reads its module when that module exports it, to all
//! or to it; an automatic module exports all its packages, and a package of no module (on the
//! class path) is visible to all.
//!
//! A type is accessible when it is public and its package visible, or in the same package; a
//! member type when its class is accessible too. A member is accessible when public, when
//! protected and in the same package or a subclass (or one of the classes around the code
//! is), when package-private and in the same package, and when private and in the same
//! top-level class. An interface's members are public.

use std::collections::{HashMap, HashSet};

use devforge_java_stubs::{Modifiers, ModuleStub, TypeKind};

use crate::class_path::ClassPath;
use crate::members::Members;

#[derive(Debug, Clone, Default)]
struct Module {
    /// Each module it requires, and whether `transitive`.
    requires: Vec<(String, bool)>,
    /// Each package it exports, with the modules it is exported to (none for all).
    exports: Vec<(String, Vec<String>)>,
    automatic: bool,
}

/// The modules of a program and their packages.
#[derive(Debug, Clone, Default)]
pub struct ModuleGraph {
    modules: HashMap<String, Module>,
    package_module: HashMap<String, String>,
}

impl ModuleGraph {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds the module a declaration declares, with the packages it holds.
    pub fn add(&mut self, module: &ModuleStub, packages: impl IntoIterator<Item = String>) {
        let node = Module {
            requires: module
                .requires
                .iter()
                .map(|r| (r.module.clone(), r.transitive))
                .collect(),
            exports: module
                .exports
                .iter()
                .map(|e| (e.package.clone(), e.to.clone()))
                .collect(),
            automatic: false,
        };
        self.insert(&module.name, node, packages);
    }

    /// Adds an automatic module: a JAR without a module declaration on the module path.
    pub fn add_automatic(&mut self, name: &str, packages: impl IntoIterator<Item = String>) {
        let node = Module {
            automatic: true,
            ..Module::default()
        };
        self.insert(name, node, packages);
    }

    fn insert(&mut self, name: &str, node: Module, packages: impl IntoIterator<Item = String>) {
        for package in packages {
            self.package_module.insert(package, name.to_string());
        }
        self.modules.insert(name.to_string(), node);
    }

    /// The module holding `package`; none for a package on the class path.
    pub fn module_of(&self, package: &str) -> Option<&str> {
        self.package_module.get(package).map(String::as_str)
    }

    /// Whether module `from` (none: the unnamed module) reads module `to`.
    pub fn reads(&self, from: Option<&str>, to: &str) -> bool {
        let Some(from) = from else {
            return true;
        };
        if from == to || to == "java.base" {
            return true;
        }
        let Some(module) = self.modules.get(from) else {
            return false;
        };
        if module.automatic {
            return true;
        }
        // What it requires, and what those require transitively.
        let mut seen: HashSet<&str> = HashSet::new();
        let mut pending: Vec<&str> = module.requires.iter().map(|(m, _)| m.as_str()).collect();
        while let Some(next) = pending.pop() {
            if !seen.insert(next) {
                continue;
            }
            if next == to {
                return true;
            }
            if let Some(required) = self.modules.get(next) {
                pending.extend(
                    required
                        .requires
                        .iter()
                        .filter(|(_, transitive)| *transitive)
                        .map(|(m, _)| m.as_str()),
                );
            }
        }
        false
    }

    /// Whether module `module` exports `package` to module `to` (none: the unnamed module).
    pub fn exports(&self, module: &str, package: &str, to: Option<&str>) -> bool {
        let Some(node) = self.modules.get(module) else {
            return true;
        };
        node.automatic
            || node.exports.iter().any(|(exported, targets)| {
                exported == package
                    && (targets.is_empty() || to.is_some_and(|to| targets.iter().any(|t| t == to)))
            })
    }

    /// Whether code in module `from` (none: the unnamed module) sees `package`.
    pub fn package_visible(&self, from: Option<&str>, package: &str) -> bool {
        match self.module_of(package) {
            None => true,
            Some(module) => {
                from == Some(module)
                    || (self.reads(from, module) && self.exports(module, package, from))
            }
        }
    }
}

/// The package of a class's binary name.
pub fn package_of(binary: &str) -> &str {
    binary.rsplit_once('.').map_or("", |(package, _)| package)
}

/// The top-level class of a binary name: `a.B$C$D` is `a.B`.
pub fn top_level_of(binary: &str) -> &str {
    binary.split_once('$').map_or(binary, |(top, _)| top)
}

/// What code in one class may use.
#[derive(Debug)]
pub struct Access<'a, C: ClassPath + ?Sized> {
    classes: &'a C,
    modules: Option<&'a ModuleGraph>,
    /// The module of the code; none for the unnamed module.
    module: Option<String>,
}

impl<'a, C: ClassPath + ?Sized> Access<'a, C> {
    /// Access from code in `module` (none: the unnamed module), packages seen through
    /// `modules` (none: no modules, every package visible).
    pub fn new(classes: &'a C, modules: Option<&'a ModuleGraph>, module: Option<String>) -> Self {
        Self {
            classes,
            modules,
            module,
        }
    }

    fn package_visible(&self, package: &str) -> bool {
        self.modules
            .is_none_or(|graph| graph.package_visible(self.module.as_deref(), package))
    }

    /// Whether code in class `from` may use type `target` (binary names).
    pub fn type_accessible(&self, from: &str, target: &str) -> bool {
        let same_package = package_of(from) == package_of(target);
        let modifiers = self.classes.class(target).map(|info| info.modifiers);
        // A member type is accessible when its class is and it is as a member.
        if let Some((outer, _)) = target.rsplit_once('$') {
            if !self.type_accessible(from, outer) {
                return false;
            }
            let outer_interface = self.classes.class(outer).is_some_and(|info| {
                matches!(info.kind, TypeKind::Interface | TypeKind::Annotation)
            });
            let modifiers = match modifiers {
                Some(_) if outer_interface => Modifiers(Modifiers::PUBLIC),
                Some(m) => m,
                None => return same_package,
            };
            return self.member_accessible(from, outer, modifiers);
        }
        match modifiers {
            Some(m) if m.has(Modifiers::PUBLIC) => {
                same_package || self.package_visible(package_of(target))
            }
            Some(_) => same_package,
            // Not known: as visible as its package.
            None => same_package || self.package_visible(package_of(target)),
        }
    }

    /// Whether code in class `from` may use a member of class `owner` with `modifiers`
    /// (binary names), its class being accessible.
    pub fn member_accessible(&self, from: &str, owner: &str, modifiers: Modifiers) -> bool {
        let interface = self
            .classes
            .class(owner)
            .is_some_and(|info| matches!(info.kind, TypeKind::Interface | TypeKind::Annotation));
        if modifiers.has(Modifiers::PRIVATE) {
            return top_level_of(from) == top_level_of(owner);
        }
        if modifiers.has(Modifiers::PUBLIC) || interface {
            return true;
        }
        if package_of(from) == package_of(owner) {
            return true;
        }
        if modifiers.has(Modifiers::PROTECTED) {
            // The class of the code or one around it is a subclass of the owner.
            let members = Members::new(self.classes);
            let mut at = Some(from);
            while let Some(class) = at {
                if class == owner || members.ancestors(class).iter().any(|a| a == owner) {
                    return true;
                }
                at = class.rsplit_once('$').map(|(outer, _)| outer);
            }
        }
        false
    }
}

#[cfg(test)]
#[path = "access_test.rs"]
mod tests;
