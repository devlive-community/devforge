//! The scope of a file's names: its imports resolved, and what a type name stands for where
//! it is written.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap};

use devforge_java_hir::{ItemTree, TypeId};
use devforge_java_stubs::{ClassRef, TypeArgument, TypeRef};

use crate::class_path::ClassPath;
use crate::members::Members;

/// What a type name stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolution {
    /// A class, by binary name.
    Class(String),
    /// A type parameter in scope.
    TypeVariable(String),
    /// More than one on-demand import brings a class of the name: their binary names.
    Ambiguous(Vec<String>),
    NotFound,
}

/// What an import brings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportResolution {
    /// `import a.B;`, `import a.B.C;`: the class.
    Class(String),
    /// `import a.*;`: the package.
    Package(String),
    /// `import a.B.*;`: the class whose member types it brings.
    Members(String),
    /// `import static a.B.m;`, `import static a.B.*;`: the class, and the member named (none
    /// for all of them).
    Static {
        class: String,
        member: Option<String>,
    },
    /// `import module m;`: the packages it exports.
    Module(Vec<String>),
    /// What it names is not there.
    NotFound,
}

/// A type with its class names resolved to binary names, and what could not be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolved {
    /// Classes by binary name, type parameters as variables; a name not resolved stays as
    /// written.
    pub ty: TypeRef,
    /// The names found nowhere, as written.
    pub unresolved: Vec<String>,
    /// The names more than one on-demand import brings, with the classes they could be.
    pub ambiguous: Vec<(String, Vec<String>)>,
}

/// The names a file sees.
pub struct FileScope<'a, C: ClassPath + ?Sized> {
    tree: &'a ItemTree,
    classes: &'a C,
    package: String,
    /// What each import resolved to, in the file's order.
    imports: Vec<ImportResolution>,
    /// Single-type imports (static ones of member types too): simple name → binary name.
    single: HashMap<String, String>,
    /// Where on-demand imports look: `java.util.` for a package, `java.util.Map$` for a
    /// class's member types; `java.lang.` last.
    on_demand: Vec<String>,
    /// How deep inherited member types are being looked for, against cycles in broken code.
    depth: Cell<usize>,
    /// The file's types by binary name.
    own: HashMap<String, TypeId>,
    /// The member types the file's types inherit, as looked for so far: every simple name in
    /// a class is looked for there first.
    inherited: RefCell<HashMap<TypeId, HashMap<String, Option<String>>>>,
}

/// How many supertypes deep inherited member types are looked for.
const MAX_DEPTH: usize = 32;

impl<C: ClassPath + ?Sized> std::fmt::Debug for FileScope<'_, C> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileScope")
            .field("package", &self.package)
            .field("imports", &self.imports)
            .finish_non_exhaustive()
    }
}

impl<'a, C: ClassPath + ?Sized> FileScope<'a, C> {
    /// The scope of the file `tree` describes, its classes in `classes`.
    pub fn new(tree: &'a ItemTree, classes: &'a C) -> Self {
        let mut scope = Self {
            tree,
            classes,
            package: tree.package.clone().unwrap_or_default(),
            imports: Vec::new(),
            single: HashMap::new(),
            on_demand: Vec::new(),
            depth: Cell::new(0),
            own: HashMap::new(),
            inherited: RefCell::default(),
        };
        for (id, _) in tree.types() {
            // Of two with one name, broken code, the first counts.
            scope.own.entry(scope.binary_name(id)).or_insert(id);
        }
        for import in &tree.imports {
            let resolved = scope.import(import);
            scope.imports.push(resolved);
        }
        scope.on_demand.push("java.lang.".to_string());
        scope
    }

    /// What each import of the file brings, in the file's order.
    pub fn imports(&self) -> &[ImportResolution] {
        &self.imports
    }

    fn import(&mut self, import: &devforge_java_hir::Import) -> ImportResolution {
        let name = import.name.as_str();
        if import.is_module {
            let packages = self.classes.module_packages(name);
            if packages.is_empty() {
                return ImportResolution::NotFound;
            }
            self.on_demand
                .extend(packages.iter().map(|package| format!("{package}.")));
            return ImportResolution::Module(packages);
        }
        if import.is_static {
            if import.on_demand {
                let Some(class) = self.canonical(name) else {
                    return ImportResolution::NotFound;
                };
                self.on_demand.push(format!("{class}$"));
                return ImportResolution::Static {
                    class,
                    member: None,
                };
            }
            let Some((owner, member)) = name.rsplit_once('.') else {
                return ImportResolution::NotFound;
            };
            let Some(class) = self.canonical(owner) else {
                return ImportResolution::NotFound;
            };
            let nested = format!("{class}${member}");
            if self.classes.has_class(&nested) {
                self.single.insert(member.to_string(), nested);
            }
            return ImportResolution::Static {
                class,
                member: Some(member.to_string()),
            };
        }
        if import.on_demand {
            if let Some(class) = self.canonical(name) {
                self.on_demand.push(format!("{class}$"));
                return ImportResolution::Members(class);
            }
            if self.classes.has_package(name) {
                self.on_demand.push(format!("{name}."));
                return ImportResolution::Package(name.to_string());
            }
            return ImportResolution::NotFound;
        }
        match self.canonical(name) {
            Some(class) => {
                let simple = name.rsplit('.').next().unwrap_or(name);
                self.single.insert(simple.to_string(), class.clone());
                ImportResolution::Class(class)
            }
            None => ImportResolution::NotFound,
        }
    }

    /// The class a fully qualified name (`java.util.Map.Entry`) names: a package, a class in
    /// it, then member classes.
    pub fn canonical(&self, name: &str) -> Option<String> {
        let segments: Vec<&str> = name.split('.').collect();
        for at in 0..segments.len() {
            let package = segments[..at].join(".");
            let class = if package.is_empty() {
                segments[at].to_string()
            } else {
                format!("{package}.{}", segments[at])
            };
            if self.classes.has_class(&class) {
                return self.members(class, &segments[at + 1..]);
            }
        }
        None
    }

    /// `class`'s member class named by `path`, one member after the other.
    fn members(&self, class: String, path: &[&str]) -> Option<String> {
        let mut binary = class;
        for segment in path {
            let direct = format!("{binary}${segment}");
            binary = if self.has(&direct) {
                direct
            } else {
                self.member_of(&binary, segment)?
            };
        }
        Some(binary)
    }

    /// The member type `name` of class `binary`, its own or inherited: from the file's own
    /// declarations when it is one of the file's types, else from the class path.
    fn member_of(&self, binary: &str, name: &str) -> Option<String> {
        let depth = self.depth.get();
        if depth > MAX_DEPTH {
            return None;
        }
        self.depth.set(depth + 1);
        let found = match self.own.get(binary) {
            Some(&id) => self.tree[id]
                .types
                .iter()
                .find(|&&m| self.tree[m].name == name)
                .map(|&m| self.binary_name(m))
                .or_else(|| self.inherited_member(id, name)),
            None => Members::new(self.classes).member_type(binary, name),
        };
        self.depth.set(depth);
        found
    }

    /// The member type `name` the file's type `id` inherits from its supertypes.
    fn inherited_member(&self, id: TypeId, name: &str) -> Option<String> {
        // Within another search the depth left decides too, so only whole ones are kept.
        if self.depth.get() > 0 {
            return self.find_inherited(id, name);
        }
        let known = |all: &HashMap<TypeId, HashMap<String, Option<String>>>| {
            all.get(&id).and_then(|names| names.get(name)).cloned()
        };
        if let Some(found) = known(&self.inherited.borrow()) {
            return found;
        }
        let found = self.find_inherited(id, name);
        self.inherited
            .borrow_mut()
            .entry(id)
            .or_default()
            .insert(name.to_string(), found.clone());
        found
    }

    fn find_inherited(&self, id: TypeId, name: &str) -> Option<String> {
        let item = &self.tree[id];
        item.extends
            .iter()
            .chain(&item.implements)
            .filter_map(|ty| match self.resolve_header_type(ty, id).ty {
                TypeRef::Class(class) => Some(class.name),
                _ => None,
            })
            .find_map(|supertype| self.member_of(&supertype, name))
    }

    /// The binary name of the file's type `id`.
    pub fn binary_name(&self, id: TypeId) -> String {
        let nested = self.tree.qualified_name(id).replace('.', "$");
        if self.package.is_empty() {
            nested
        } else {
            format!("{}.{nested}", self.package)
        }
    }

    /// What the type name `name` (as written: `List`, `Map.Entry`, `java.util.List`) stands
    /// for in type `enclosing` (none at the top of the file), with the type parameters
    /// `type_params` of a method around it.
    pub fn resolve(
        &self,
        name: &str,
        enclosing: Option<TypeId>,
        type_params: &[String],
    ) -> Resolution {
        let segments: Vec<&str> = name.split('.').collect();
        let Some((first, rest)) = segments.split_first() else {
            return Resolution::NotFound;
        };
        match self.resolve_simple(first, enclosing, type_params) {
            Resolution::Class(class) => match self.members(class, rest) {
                Some(member) => Resolution::Class(member),
                None => Resolution::NotFound,
            },
            Resolution::TypeVariable(variable) if rest.is_empty() => {
                Resolution::TypeVariable(variable)
            }
            Resolution::TypeVariable(_) => Resolution::NotFound,
            Resolution::Ambiguous(found) => Resolution::Ambiguous(found),
            Resolution::NotFound if !rest.is_empty() => self
                .canonical(name)
                .map_or(Resolution::NotFound, Resolution::Class),
            Resolution::NotFound => Resolution::NotFound,
        }
    }

    /// A simple type name, from the innermost scope out.
    fn resolve_simple(
        &self,
        name: &str,
        enclosing: Option<TypeId>,
        type_params: &[String],
    ) -> Resolution {
        if type_params.iter().any(|p| p == name) {
            return Resolution::TypeVariable(name.to_string());
        }
        let mut at = enclosing;
        while let Some(id) = at {
            let item = &self.tree[id];
            if let Some(&member) = item.types.iter().find(|&&m| self.tree[m].name == name) {
                return Resolution::Class(self.binary_name(member));
            }
            if let Some(member) = self.inherited_member(id, name) {
                return Resolution::Class(member);
            }
            if item.name == name {
                return Resolution::Class(self.binary_name(id));
            }
            if item.type_parameters.iter().any(|p| p.name == name) {
                return Resolution::TypeVariable(name.to_string());
            }
            at = item.outer;
        }
        if let Some(class) = self.single.get(name) {
            return Resolution::Class(class.clone());
        }
        if let Some(&own) = self
            .tree
            .top_level
            .iter()
            .find(|&&id| self.tree[id].name == name)
        {
            return Resolution::Class(self.binary_name(own));
        }
        let same_package = if self.package.is_empty() {
            name.to_string()
        } else {
            format!("{}.{name}", self.package)
        };
        if self.classes.has_class(&same_package) {
            return Resolution::Class(same_package);
        }
        let found: BTreeSet<String> = self
            .on_demand
            .iter()
            .map(|prefix| format!("{prefix}{name}"))
            .filter(|class| self.classes.has_class(class))
            .collect();
        match found.len() {
            0 => Resolution::NotFound,
            1 => Resolution::Class(found.into_iter().next().unwrap_or_default()),
            _ => Resolution::Ambiguous(found.into_iter().collect()),
        }
    }

    /// A type of the header of type `id` (what it extends, implements or permits) resolved:
    /// in the scope around the type, with its own type parameters.
    pub fn resolve_header_type(&self, ty: &TypeRef, id: TypeId) -> Resolved {
        let own: Vec<String> = self.tree[id]
            .type_parameters
            .iter()
            .map(|p| p.name.clone())
            .collect();
        self.resolve_type(ty, self.tree[id].outer, &own)
    }

    /// `ty` with its class names resolved, written in type `enclosing` with the type
    /// parameters `type_params` of a method around it.
    pub fn resolve_type(
        &self,
        ty: &TypeRef,
        enclosing: Option<TypeId>,
        type_params: &[String],
    ) -> Resolved {
        let mut resolved = Resolved {
            ty: TypeRef::Unknown,
            unresolved: Vec::new(),
            ambiguous: Vec::new(),
        };
        resolved.ty = self.walk(ty, enclosing, type_params, &mut resolved);
        resolved
    }

    fn walk(
        &self,
        ty: &TypeRef,
        enclosing: Option<TypeId>,
        type_params: &[String],
        out: &mut Resolved,
    ) -> TypeRef {
        match ty {
            TypeRef::Primitive(_) | TypeRef::Variable(_) | TypeRef::Unknown => ty.clone(),
            TypeRef::Array(element) => {
                TypeRef::Array(Box::new(self.walk(element, enclosing, type_params, out)))
            }
            TypeRef::Class(class) => self.class(class, enclosing, type_params, out),
        }
    }

    fn class(
        &self,
        class: &ClassRef,
        enclosing: Option<TypeId>,
        type_params: &[String],
        out: &mut Resolved,
    ) -> TypeRef {
        let arguments: Vec<TypeArgument> = class
            .arguments
            .iter()
            .map(|argument| match argument {
                TypeArgument::Type(t) => {
                    TypeArgument::Type(self.walk(t, enclosing, type_params, out))
                }
                TypeArgument::Any => TypeArgument::Any,
                TypeArgument::Extends(t) => {
                    TypeArgument::Extends(self.walk(t, enclosing, type_params, out))
                }
                TypeArgument::Super(t) => {
                    TypeArgument::Super(self.walk(t, enclosing, type_params, out))
                }
            })
            .collect();
        // `Outer<A>.Inner<B>`: the member of the outer class resolved first.
        let (outer, resolution) = match &class.outer {
            Some(outer) => {
                let outer = self.class(outer, enclosing, type_params, out);
                let resolution = match &outer {
                    TypeRef::Class(resolved) if self.has(&resolved.name) => {
                        let member = format!("{}${}", resolved.name, class.name.replace('.', "$"));
                        if self.has(&member) {
                            Resolution::Class(member)
                        } else {
                            Resolution::NotFound
                        }
                    }
                    _ => Resolution::NotFound,
                };
                (Some(Box::new(outer)), resolution)
            }
            None => (None, self.resolve(&class.name, enclosing, type_params)),
        };
        match resolution {
            Resolution::Class(name) => TypeRef::Class(ClassRef {
                name,
                arguments,
                outer: outer.and_then(|o| match *o {
                    TypeRef::Class(c) => Some(Box::new(c)),
                    _ => None,
                }),
            }),
            Resolution::TypeVariable(name) => TypeRef::Variable(name),
            Resolution::Ambiguous(found) => {
                out.ambiguous.push((class.name.clone(), found));
                TypeRef::Class(ClassRef {
                    name: class.name.clone(),
                    arguments,
                    outer: None,
                })
            }
            Resolution::NotFound => {
                out.unresolved.push(class.name.clone());
                TypeRef::Class(ClassRef {
                    name: class.name.clone(),
                    arguments,
                    outer: None,
                })
            }
        }
    }

    /// Whether the class `binary` is there: on the class path, or one of the file's own
    /// types (the file being edited may not be on the class path as it is now).
    fn has(&self, binary: &str) -> bool {
        self.classes.has_class(binary)
            || self
                .tree
                .types()
                .any(|(id, _)| self.binary_name(id) == binary)
    }
}

#[cfg(test)]
#[path = "scope_test.rs"]
mod tests;
