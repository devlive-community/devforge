use devforge_java_hir::ItemTree;
use devforge_java_stubs::{ClassRef, TypeArgument, TypeRef};

use super::{FileScope, ImportResolution, Resolution};
use crate::class_path::ClassSet;

fn classes() -> ClassSet {
    let mut set = ClassSet::new();
    for class in [
        "java.lang.Object",
        "java.lang.String",
        "java.lang.Override",
        "java.util.List",
        "java.util.Map",
        "java.util.Map$Entry",
        "java.awt.List",
        "java.awt.Color",
        "java.util.concurrent.Future",
        "demo.Helper",
        "demo.String",
        "other.Util",
        "other.Util$Nested",
    ] {
        set.add_class(class);
    }
    set.add_export("java.desktop", "java.awt");
    set
}

fn class(name: &str) -> Resolution {
    Resolution::Class(name.to_string())
}

const TEXT: &str = "package demo;\n\
    import java.util.*;\n\
    import java.util.Map.Entry;\n\
    import static other.Util.Nested;\n\
    import static other.Util.*;\n\
    import missing.Thing;\n\
    import java.awt.*;\n\
    class Box<T> {\n\
      class Item {}\n\
      static class Shelf<E> { class Slot {} }\n\
    }\n";

#[test]
fn imports_resolve_to_what_they_bring() {
    let (tree, _) = ItemTree::parse(TEXT, "Box");
    let set = classes();
    let scope = FileScope::new(&tree, &set);
    assert_eq!(
        scope.imports(),
        [
            ImportResolution::Package("java.util".into()),
            ImportResolution::Class("java.util.Map$Entry".into()),
            ImportResolution::Static {
                class: "other.Util".into(),
                member: Some("Nested".into())
            },
            ImportResolution::Static {
                class: "other.Util".into(),
                member: None
            },
            ImportResolution::NotFound,
            ImportResolution::Package("java.awt".into()),
        ]
    );
}

#[test]
fn names_resolve_from_the_innermost_scope_out() {
    let (tree, _) = ItemTree::parse(TEXT, "Box");
    let set = classes();
    let scope = FileScope::new(&tree, &set);
    let boxed = tree.top_level[0];
    let shelf = tree[boxed].types[1];
    // Type parameters: the method's, then the enclosing types'.
    assert_eq!(
        scope.resolve("U", Some(shelf), &["U".into()]),
        Resolution::TypeVariable("U".into())
    );
    assert_eq!(
        scope.resolve("E", Some(shelf), &[]),
        Resolution::TypeVariable("E".into())
    );
    assert_eq!(
        scope.resolve("T", Some(shelf), &[]),
        Resolution::TypeVariable("T".into())
    );
    assert_eq!(
        scope.resolve("T", None, &[]),
        Resolution::NotFound,
        "out of its class"
    );
    // Member types of the enclosing types, and the types themselves.
    assert_eq!(
        scope.resolve("Slot", Some(shelf), &[]),
        class("demo.Box$Shelf$Slot")
    );
    assert_eq!(
        scope.resolve("Item", Some(shelf), &[]),
        class("demo.Box$Item")
    );
    assert_eq!(
        scope.resolve("Shelf.Slot", None, &[]),
        Resolution::NotFound,
        "a member type is not in scope outside its class"
    );
    assert_eq!(
        scope.resolve("Box.Shelf.Slot", None, &[]),
        class("demo.Box$Shelf$Slot"),
        "through the file's own types"
    );
    // Imports, the package, java.lang.
    assert_eq!(
        scope.resolve("Entry", None, &[]),
        class("java.util.Map$Entry")
    );
    assert_eq!(
        scope.resolve("Nested", None, &[]),
        class("other.Util$Nested")
    );
    assert_eq!(scope.resolve("Helper", None, &[]), class("demo.Helper"));
    assert_eq!(
        scope.resolve("String", None, &[]),
        class("demo.String"),
        "the package before java.lang"
    );
    assert_eq!(
        scope.resolve("Object", None, &[]),
        class("java.lang.Object")
    );
    assert_eq!(scope.resolve("Color", None, &[]), class("java.awt.Color"));
    assert_eq!(
        scope.resolve("List", None, &[]),
        Resolution::Ambiguous(vec!["java.awt.List".into(), "java.util.List".into()]),
        "two on-demand imports bring it"
    );
    // Qualified names: a type then its members, or a package then a type.
    assert_eq!(
        scope.resolve("Map.Entry", None, &[]),
        class("java.util.Map$Entry")
    );
    assert_eq!(
        scope.resolve("java.util.Map.Entry", None, &[]),
        class("java.util.Map$Entry")
    );
    assert_eq!(
        scope.resolve("java.util.concurrent.Future", None, &[]),
        class("java.util.concurrent.Future")
    );
    assert_eq!(
        scope.resolve("Map.Missing", None, &[]),
        Resolution::NotFound
    );
    assert_eq!(scope.resolve("Nowhere", None, &[]), Resolution::NotFound);
}

#[test]
fn types_resolve_with_their_arguments_and_say_what_they_miss() {
    let (tree, _) = ItemTree::parse(TEXT, "Box");
    let set = classes();
    let scope = FileScope::new(&tree, &set);
    let boxed = tree.top_level[0];
    let written = TypeRef::Class(ClassRef {
        name: "Map".into(),
        arguments: vec![
            TypeArgument::Type(TypeRef::Class(ClassRef::named("T"))),
            TypeArgument::Extends(TypeRef::Array(Box::new(TypeRef::Class(ClassRef::named(
                "Gone",
            ))))),
        ],
        outer: None,
    });
    let resolved = scope.resolve_type(&written, Some(boxed), &[]);
    assert_eq!(
        resolved.ty,
        TypeRef::Class(ClassRef {
            name: "java.util.Map".into(),
            arguments: vec![
                TypeArgument::Type(TypeRef::Variable("T".into())),
                TypeArgument::Extends(TypeRef::Array(Box::new(TypeRef::Class(ClassRef::named(
                    "Gone"
                ))))),
            ],
            outer: None,
        })
    );
    assert_eq!(resolved.unresolved, ["Gone"]);
    let list = scope.resolve_type(&TypeRef::Class(ClassRef::named("List")), None, &[]);
    assert_eq!(list.ambiguous.len(), 1);
    assert_eq!(scope.binary_name(tree[boxed].types[1]), "demo.Box$Shelf");
}

#[test]
fn a_types_header_sees_its_own_type_parameters_not_its_members() {
    let (tree, _) = ItemTree::parse(
        "package demo; class Outer { static class Node<T> extends Base<T> { class Base<X> {} } }",
        "Outer",
    );
    let mut set = classes();
    set.add_class("demo.Base");
    let scope = FileScope::new(&tree, &set);
    let node = tree[tree.top_level[0]].types[0];
    let resolved = scope.resolve_header_type(&tree[node].extends[0], node);
    assert_eq!(
        resolved.ty,
        TypeRef::Class(ClassRef {
            name: "demo.Base".into(),
            arguments: vec![TypeArgument::Type(TypeRef::Variable("T".into()))],
            outer: None,
        })
    );
    assert!(resolved.unresolved.is_empty());
}
