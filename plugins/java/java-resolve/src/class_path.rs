//! The classes a file sees.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use devforge_java_hir::ItemTree;
use devforge_java_stubs::{
    ClassRef, FieldStub, FileStub, MethodStub, Modifiers, TypeArgument, TypeKind, TypeRef, TypeStub,
};

use crate::scope::{FileScope, Resolution};

/// What a class declares, its types resolved: classes by binary name, type parameters as
/// variables.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassInfo {
    pub kind: TypeKind,
    pub modifiers: Modifiers,
    pub type_parameters: Vec<String>,
    /// The bounds of each type parameter, in their order: none for `Object`.
    pub type_parameter_bounds: Vec<Vec<TypeRef>>,
    /// None for `java.lang.Object` and for interfaces.
    pub superclass: Option<TypeRef>,
    pub interfaces: Vec<TypeRef>,
    /// The simple names of its member types.
    pub member_types: Vec<String>,
    pub fields: Vec<FieldStub>,
    pub methods: Vec<MethodStub>,
    /// The names of the annotations on the class: binary names, or as written where a name
    /// of the sources did not resolve.
    pub annotations: Vec<String>,
}

impl ClassInfo {
    /// What a stub's type declares, its types as they are in the stub, with the supertypes
    /// a class has without writing them: `Object`, `Enum<E>`, `Record`, `Annotation`.
    fn of(binary: &str, ty: &TypeStub, extends: Vec<TypeRef>, implements: Vec<TypeRef>) -> Self {
        let class = |name: &str| TypeRef::Class(ClassRef::named(name));
        let (superclass, interfaces) = match ty.kind {
            TypeKind::Interface => (None, extends),
            TypeKind::Annotation => {
                let mut interfaces = extends;
                if interfaces.is_empty() {
                    interfaces.push(class("java.lang.annotation.Annotation"));
                }
                (None, interfaces)
            }
            TypeKind::Enum => (
                extends.into_iter().next().or_else(|| {
                    Some(TypeRef::Class(ClassRef {
                        name: "java.lang.Enum".into(),
                        arguments: vec![TypeArgument::Type(class(binary))],
                        outer: None,
                    }))
                }),
                implements,
            ),
            TypeKind::Record => (
                extends
                    .into_iter()
                    .next()
                    .or_else(|| Some(class("java.lang.Record"))),
                implements,
            ),
            TypeKind::Class => (
                extends
                    .into_iter()
                    .next()
                    .or_else(|| (binary != "java.lang.Object").then(|| class("java.lang.Object"))),
                implements,
            ),
        };
        Self {
            kind: ty.kind,
            modifiers: ty.modifiers,
            type_parameters: ty.type_parameters.iter().map(|p| p.name.clone()).collect(),
            type_parameter_bounds: ty
                .type_parameters
                .iter()
                .map(|p| p.bounds.clone())
                .collect(),
            superclass,
            interfaces,
            member_types: ty.types.iter().map(|t| t.name.clone()).collect(),
            fields: ty.fields.clone(),
            methods: ty.methods.clone(),
            annotations: ty.annotations.iter().map(|a| a.name.clone()).collect(),
        }
    }
}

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

    /// What the class `binary` declares, when known.
    fn class(&self, binary: &str) -> Option<Arc<ClassInfo>> {
        let _ = binary;
        None
    }
}

/// Classes kept in memory.
#[derive(Debug, Clone, Default)]
pub struct ClassSet {
    classes: HashSet<String>,
    packages: HashSet<String>,
    modules: BTreeMap<String, BTreeSet<String>>,
    infos: HashMap<String, Arc<ClassInfo>>,
    /// The module each package of a module's is in: the JDK's.
    package_modules: HashMap<String, String>,
}

impl ClassSet {
    pub fn new() -> Self {
        Self::default()
    }

    /// Every top-level class, by binary name, in no order.
    pub fn top_level_classes(&self) -> impl Iterator<Item = &str> {
        self.classes
            .iter()
            .map(String::as_str)
            .filter(|binary| !binary.contains('$'))
    }

    /// Says package `package` is in module `module`: it is seen outside the module only when
    /// the module exports it.
    pub fn add_module_package(&mut self, module: &str, package: &str) {
        if !self.package_modules.contains_key(package) {
            self.package_modules
                .insert(package.to_string(), module.to_string());
        }
    }

    /// Whether code outside any module sees package `package`: one in no module, or one its
    /// module exports to everyone.
    pub fn exported(&self, package: &str) -> bool {
        self.package_modules.get(package).is_none_or(|module| {
            self.modules
                .get(module)
                .is_some_and(|exported| exported.contains(package))
        })
    }

    /// The top-level classes of package `package` (dotted; empty for the unnamed package), by
    /// binary name, sorted.
    pub fn classes_in(&self, package: &str) -> Vec<String> {
        let mut found: Vec<String> = self
            .classes
            .iter()
            .filter(|binary| {
                let (own, name) = binary.rsplit_once('.').unwrap_or(("", binary));
                own == package && !name.contains('$')
            })
            .cloned()
            .collect();
        found.sort_unstable();
        found
    }

    /// Whether some class is in package `package` or in one under it.
    pub fn has_package(&self, package: &str) -> bool {
        self.packages.contains(package)
    }

    /// The packages right under `package` (the top-level ones for an empty name), by dotted
    /// name, sorted.
    pub fn packages_in(&self, package: &str) -> Vec<String> {
        let mut found: Vec<String> = self
            .packages
            .iter()
            .filter(|name| match name.rsplit_once('.') {
                Some((parent, _)) => parent == package,
                None => package.is_empty(),
            })
            .cloned()
            .collect();
        found.sort_unstable();
        found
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

    /// Adds the classes of source files, with what they declare: their names first, then
    /// their declarations resolved against every class there is by then.
    pub fn add_sources(&mut self, files: &[ItemTree]) {
        for tree in files {
            let package = tree.package.clone().unwrap_or_default();
            for (id, _) in tree.types() {
                let nested = tree.qualified_name(id).replace('.', "$");
                let binary = if package.is_empty() {
                    nested
                } else {
                    format!("{package}.{nested}")
                };
                self.add_class(&binary);
            }
        }
        let mut infos = Vec::new();
        for tree in files {
            let scope = FileScope::new(tree, &*self);
            for (id, item) in tree.types() {
                let binary = scope.binary_name(id);
                let header = |types: &[TypeRef]| -> Vec<TypeRef> {
                    types
                        .iter()
                        .map(|t| scope.resolve_header_type(t, id).ty)
                        .collect()
                };
                let mut stub = TypeStub::new(item.kind, item.name.clone());
                stub.modifiers = item.modifiers;
                stub.annotations = item
                    .annotations
                    .iter()
                    .map(|annotation| {
                        let mut annotation = annotation.clone();
                        if let Resolution::Class(binary) =
                            scope.resolve(&annotation.name, item.outer, &[])
                        {
                            annotation.name = binary;
                        }
                        annotation
                    })
                    .collect();
                stub.type_parameters.clone_from(&item.type_parameters);
                for parameter in &mut stub.type_parameters {
                    for bound in &mut parameter.bounds {
                        *bound = scope.resolve_header_type(bound, id).ty;
                    }
                }
                stub.types = item
                    .types
                    .iter()
                    .map(|&m| TypeStub::new(tree[m].kind, tree[m].name.clone()))
                    .collect();
                let resolve =
                    |ty: &TypeRef, params: &[String]| scope.resolve_type(ty, Some(id), params).ty;
                stub.fields = item
                    .fields
                    .iter()
                    .map(|&f| {
                        let field = &tree[f];
                        FieldStub {
                            name: field.name.clone(),
                            modifiers: field.modifiers,
                            annotations: field.annotations.clone(),
                            ty: resolve(&field.ty, &[]),
                            initializer: field.initializer.clone(),
                            offset: None,
                        }
                    })
                    .collect();
                stub.methods = item
                    .methods
                    .iter()
                    .map(|&m| {
                        let method = &tree[m];
                        let params: Vec<String> = method
                            .type_parameters
                            .iter()
                            .map(|p| p.name.clone())
                            .collect();
                        let mut type_parameters = method.type_parameters.clone();
                        for parameter in &mut type_parameters {
                            for bound in &mut parameter.bounds {
                                *bound = resolve(bound, &params);
                            }
                        }
                        let mut parameters = method.parameters.clone();
                        for parameter in &mut parameters {
                            parameter.ty = resolve(&parameter.ty, &params);
                        }
                        MethodStub {
                            name: method.name.clone(),
                            modifiers: method.modifiers,
                            annotations: method.annotations.clone(),
                            type_parameters,
                            parameters,
                            return_type: resolve(&method.return_type, &params),
                            throws: method.throws.iter().map(|t| resolve(t, &params)).collect(),
                            default_value: method.default_value.clone(),
                            offset: None,
                        }
                    })
                    .collect();
                let info = ClassInfo::of(
                    &binary,
                    &stub,
                    header(&item.extends),
                    header(&item.implements),
                );
                infos.push((binary, info));
            }
        }
        for (binary, info) in infos {
            self.infos.insert(binary, Arc::new(info));
        }
    }

    /// Adds the classes a stub declares, member classes too; a class file's stub with what
    /// they declare.
    pub fn add_stub(&mut self, stub: &FileStub) {
        fn walk(
            set: &mut ClassSet,
            prefix: &str,
            separator: char,
            types: &[TypeStub],
            binary: bool,
        ) {
            for ty in types {
                let name = if prefix.is_empty() {
                    ty.name.clone()
                } else {
                    format!("{prefix}{separator}{}", ty.name)
                };
                set.add_class(&name);
                if binary {
                    let info = ClassInfo::of(&name, ty, ty.extends.clone(), ty.implements.clone());
                    set.infos.insert(name.clone(), Arc::new(info));
                }
                walk(set, &name, '$', &ty.types, binary);
            }
        }
        let package = stub.package.clone().unwrap_or_default();
        walk(self, &package, '.', &stub.types, stub.binary);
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

    /// Adds what `other` has; a class of both is as `other` declares it.
    pub fn add_set(&mut self, other: &ClassSet) {
        self.classes.extend(other.classes.iter().cloned());
        self.packages.extend(other.packages.iter().cloned());
        for (module, exported) in &other.modules {
            let own = self.modules.entry(module.clone()).or_default();
            own.extend(exported.iter().cloned());
        }
        let infos = other.infos.iter();
        self.infos
            .extend(infos.map(|(name, info)| (name.clone(), Arc::clone(info))));
        for (package, module) in &other.package_modules {
            self.add_module_package(module, package);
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

    fn class(&self, binary: &str) -> Option<Arc<ClassInfo>> {
        self.infos.get(binary).cloned()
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
