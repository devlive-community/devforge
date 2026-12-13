//! The members of a class with what it inherits (JLS 8.2, 8.3, 8.4.8, 9.2): its supertypes,
//! its member types, the field a name stands for and the methods of a name it has.
//!
//! Signatures are compared erased, type variables taken as `Object`: a method a subclass
//! declares with the same name and parameter types overrides (or hides) the one it inherits.
//! Private members, constructors and an interface's static methods are not inherited; every
//! interface has the public methods of `Object`.

use std::collections::{HashSet, VecDeque};
use std::sync::Arc;

use devforge_java_stubs::{FieldStub, MethodStub, Modifiers, TypeKind, TypeRef};

use crate::class_path::{ClassInfo, ClassPath};

/// The root of every class.
pub const OBJECT: &str = "java.lang.Object";
/// How many classes one lookup visits at most, against cycles in broken code.
const MAX_VISITED: usize = 4_096;

/// What a field name stands for in a class.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldLookup {
    /// The class declaring it, and the field.
    Found(String, FieldStub),
    /// Inherited from more than one supertype: the classes declaring them.
    Ambiguous(Vec<String>),
    NotFound,
}

/// A method a class has: the class declaring it, and the method.
pub type Member = (String, MethodStub);

/// The members of classes on a class path.
#[derive(Debug)]
pub struct Members<'a, C: ClassPath + ?Sized> {
    classes: &'a C,
}

/// The binary name of a class type, its arguments dropped.
fn erased_class(ty: &TypeRef) -> Option<&str> {
    match ty {
        TypeRef::Class(class) => Some(class.name.as_str()),
        _ => None,
    }
}

/// A type erased for comparing signatures.
fn erasure(ty: &TypeRef) -> String {
    match ty {
        TypeRef::Primitive(p) => p.keyword().to_string(),
        TypeRef::Class(class) => class.name.clone(),
        TypeRef::Variable(_) | TypeRef::Unknown => OBJECT.to_string(),
        TypeRef::Array(element) => format!("{}[]", erasure(element)),
    }
}

/// The erased parameter types of a method.
pub fn erased_parameters(method: &MethodStub) -> Vec<String> {
    method.parameters.iter().map(|p| erasure(&p.ty)).collect()
}

impl<'a, C: ClassPath + ?Sized> Members<'a, C> {
    pub fn new(classes: &'a C) -> Self {
        Self { classes }
    }

    fn info(&self, binary: &str) -> Option<Arc<ClassInfo>> {
        self.classes.class(binary)
    }

    /// The direct supertypes of `binary`: its superclass, then its interfaces; `Object` for
    /// an interface with none.
    pub fn supertypes(&self, binary: &str) -> Vec<String> {
        let Some(info) = self.info(binary) else {
            return Vec::new();
        };
        let mut found: Vec<String> = info
            .superclass
            .iter()
            .chain(&info.interfaces)
            .filter_map(erased_class)
            .map(str::to_string)
            .collect();
        if found.is_empty()
            && binary != OBJECT
            && matches!(info.kind, TypeKind::Interface | TypeKind::Annotation)
        {
            found.push(OBJECT.to_string());
        }
        found
    }

    /// Every supertype of `binary`, nearest first, each once.
    pub fn ancestors(&self, binary: &str) -> Vec<String> {
        let mut seen: HashSet<String> = HashSet::from([binary.to_string()]);
        let mut order = Vec::new();
        let mut pending: VecDeque<String> = self.supertypes(binary).into();
        while let Some(next) = pending.pop_front() {
            if order.len() >= MAX_VISITED || !seen.insert(next.clone()) {
                continue;
            }
            pending.extend(self.supertypes(&next));
            order.push(next);
        }
        order
    }

    /// The member type `name` of `binary`: its own, else the nearest one it inherits.
    pub fn member_type(&self, binary: &str, name: &str) -> Option<String> {
        std::iter::once(binary.to_string())
            .chain(self.ancestors(binary))
            .find_map(|class| {
                let own = format!("{class}${name}");
                let declared = self
                    .info(&class)
                    .is_some_and(|info| info.member_types.iter().any(|m| m == name));
                (declared || self.classes.has_class(&own)).then_some(own)
            })
    }

    /// The field `name` of `binary`: declared by it, else inherited from exactly one of its
    /// supertypes (JLS 8.3.3).
    pub fn field(&self, binary: &str, name: &str) -> FieldLookup {
        let mut visited = HashSet::new();
        let mut found = Vec::new();
        self.collect_field(binary, name, &mut visited, &mut found);
        let mut owners: Vec<String> = found.iter().map(|(owner, _)| owner.clone()).collect();
        owners.dedup();
        match owners.len() {
            0 => FieldLookup::NotFound,
            1 => found
                .into_iter()
                .next()
                .map_or(FieldLookup::NotFound, |(owner, field)| {
                    FieldLookup::Found(owner, field)
                }),
            _ => FieldLookup::Ambiguous(owners),
        }
    }

    fn collect_field(
        &self,
        binary: &str,
        name: &str,
        visited: &mut HashSet<String>,
        found: &mut Vec<(String, FieldStub)>,
    ) {
        let inherited = !visited.is_empty();
        if visited.len() >= MAX_VISITED || !visited.insert(binary.to_string()) {
            return;
        }
        let Some(info) = self.info(binary) else {
            return;
        };
        if let Some(field) = info.fields.iter().find(|f| f.name == name) {
            // Declaring it hides the ones above; a private one is not inherited either.
            if !(inherited && field.modifiers.has(Modifiers::PRIVATE))
                && found.iter().all(|(owner, _)| owner != binary)
            {
                found.push((binary.to_string(), field.clone()));
            }
            return;
        }
        for supertype in self.supertypes(binary) {
            self.collect_field(&supertype, name, visited, found);
        }
    }

    /// The methods named `name` that `binary` has: its own, then those it inherits that none
    /// nearer overrides, the nearest first.
    pub fn methods(&self, binary: &str, name: &str) -> Vec<Member> {
        let mut found: Vec<Member> = Vec::new();
        let mut signatures: HashSet<Vec<String>> = HashSet::new();
        let classes = std::iter::once(binary.to_string()).chain(self.ancestors(binary));
        for class in classes {
            let Some(info) = self.info(&class) else {
                continue;
            };
            let inherited = class != binary;
            let interface = matches!(info.kind, TypeKind::Interface | TypeKind::Annotation);
            for method in info.methods.iter().filter(|m| m.name == name) {
                if method.modifiers.has(Modifiers::CONSTRUCTOR) {
                    continue;
                }
                if inherited
                    && (method.modifiers.has(Modifiers::PRIVATE)
                        || (interface && method.modifiers.has(Modifiers::STATIC)))
                {
                    continue;
                }
                if signatures.insert(erased_parameters(method)) {
                    found.push((class.clone(), method.clone()));
                }
            }
        }
        found
    }

    /// The constructors `binary` declares.
    pub fn constructors(&self, binary: &str) -> Vec<MethodStub> {
        self.info(binary)
            .map(|info| {
                info.methods
                    .iter()
                    .filter(|m| m.modifiers.has(Modifiers::CONSTRUCTOR))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }
}

#[cfg(test)]
#[path = "members_test.rs"]
mod tests;
