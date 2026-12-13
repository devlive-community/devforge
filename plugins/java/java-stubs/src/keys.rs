//! The keys of the stub indexes: what finds a declaration without reading every file. Each key
//! keeps where the declaration's name stands in the file; a binary stub, which has no text,
//! keeps the key alone.

use std::collections::BTreeMap;

use crate::model::*;

/// Types by their simple name: `Entry`.
pub const CLASSES: &str = "java.classes";
/// Types by their canonical name: `java.util.Map.Entry`.
pub const QUALIFIED: &str = "java.qualified";
/// Methods, fields, enum constants and record components by name.
pub const MEMBERS: &str = "java.members";
/// Declarations by the simple name of an annotation they carry: `Override`.
pub const ANNOTATIONS: &str = "java.annotations";
/// Types by the simple name of a direct supertype, for the implementations of a type.
pub const SUPERTYPES: &str = "java.supertypes";

/// Every stub index.
pub const INDEXES: [&str; 5] = [CLASSES, QUALIFIED, MEMBERS, ANNOTATIONS, SUPERTYPES];

/// Each index's keys, with where each key's declarations stand.
pub type Keys = BTreeMap<&'static str, BTreeMap<String, Vec<u32>>>;

/// The keys of the stub indexes in `stub`.
pub fn stub_keys(stub: &FileStub) -> Keys {
    let mut keys: Keys = INDEXES.iter().map(|i| (*i, BTreeMap::new())).collect();
    let mut add = |index: &'static str, key: &str, offset: Option<u32>| {
        if key.is_empty() {
            return;
        }
        let found = keys
            .entry(index)
            .or_default()
            .entry(key.to_string())
            .or_default();
        found.extend(offset);
    };
    for (name, ty) in stub.all_types() {
        add(CLASSES, &ty.name, ty.offset);
        add(QUALIFIED, &name, ty.offset);
        for annotation in &ty.annotations {
            add(ANNOTATIONS, simple(&annotation.name), ty.offset);
        }
        for supertype in ty.extends.iter().chain(&ty.implements) {
            if let TypeRef::Class(class) = supertype {
                add(SUPERTYPES, simple(&class.name), ty.offset);
            }
        }
        for component in &ty.components {
            add(MEMBERS, &component.name, component.offset);
            for annotation in &component.annotations {
                add(ANNOTATIONS, simple(&annotation.name), component.offset);
            }
        }
        for field in &ty.fields {
            add(MEMBERS, &field.name, field.offset);
            for annotation in &field.annotations {
                add(ANNOTATIONS, simple(&annotation.name), field.offset);
            }
        }
        for method in &ty.methods {
            if !method.modifiers.has(Modifiers::CONSTRUCTOR) {
                add(MEMBERS, &method.name, method.offset);
            }
            let annotations = method
                .annotations
                .iter()
                .chain(method.parameters.iter().flat_map(|p| &p.annotations));
            for annotation in annotations {
                add(ANNOTATIONS, simple(&annotation.name), method.offset);
            }
        }
    }
    keys
}

/// The last part of a name as written or binary: `Map.Entry` and `java.util.Map$Entry` are
/// `Entry`.
fn simple(name: &str) -> &str {
    name.rsplit(['.', '$']).next().unwrap_or(name)
}

#[cfg(test)]
#[path = "keys_test.rs"]
mod tests;
