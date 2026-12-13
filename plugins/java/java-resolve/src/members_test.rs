use devforge_java_hir::ItemTree;

use super::{FieldLookup, Members};
use crate::class_path::{ClassPath, ClassSet};
use crate::scope::{FileScope, Resolution};

/// Classes with a small `java.lang`.
fn base() -> ClassSet {
    let mut set = ClassSet::new();
    let (lang, _) = ItemTree::parse(
        "package java.lang; public class Object { public String toString() { return null; } public boolean equals(Object o) { return false; } private void secret() {} }\n\
         class String {}",
        "Object",
    );
    set.add_sources(&[lang]);
    set
}

const SHAPES: &str = "package shapes;\n\
    import java.lang.*;\n\
    public interface Shape { int SIDES = 0; double area(); static Shape unit() { return null; } interface Visitor {} }\n\
    abstract class Base implements Shape { protected int SIDES = 1; private int hidden; public String toString() { return \"\"; } public abstract double area(); static class Node {} Base(int n) {} }\n\
    class Square extends Base implements Comparable<Square> { int side; public double area() { return 0; } Node first; Visitor visitor; Square() { super(4); } }\n\
    interface Named { String NAME = \"\"; }\n\
    interface Labeled { String NAME = \"x\"; }\n\
    class Both implements Named, Labeled {}\n\
    enum Color { RED }\n\
    record Point(int x) {}\n";

fn set() -> ClassSet {
    let mut set = base();
    set.add_class("java.lang.Comparable");
    set.add_class("java.lang.Enum");
    set.add_class("java.lang.Record");
    set.add_sources(&[ItemTree::parse(SHAPES, "Shape").0]);
    set
}

#[test]
fn supertypes_include_those_a_class_has_without_writing_them() {
    let set = set();
    let members = Members::new(&set);
    assert_eq!(
        members.supertypes("shapes.Square"),
        ["shapes.Base", "java.lang.Comparable"]
    );
    assert_eq!(
        members.supertypes("shapes.Base"),
        ["java.lang.Object", "shapes.Shape"]
    );
    assert_eq!(
        members.supertypes("shapes.Shape"),
        ["java.lang.Object"],
        "an interface has Object's methods"
    );
    assert_eq!(members.supertypes("shapes.Color"), ["java.lang.Enum"]);
    assert_eq!(members.supertypes("shapes.Point"), ["java.lang.Record"]);
    assert_eq!(
        members.ancestors("shapes.Square"),
        [
            "shapes.Base",
            "java.lang.Comparable",
            "java.lang.Object",
            "shapes.Shape"
        ]
    );
    assert!(members.supertypes("java.lang.Object").is_empty());
}

#[test]
fn member_types_fields_and_methods_are_inherited() {
    let set = set();
    let members = Members::new(&set);
    assert_eq!(
        members.member_type("shapes.Square", "Node").as_deref(),
        Some("shapes.Base$Node")
    );
    assert_eq!(
        members.member_type("shapes.Square", "Visitor").as_deref(),
        Some("shapes.Shape$Visitor")
    );
    assert_eq!(members.member_type("shapes.Square", "Gone"), None);

    let owner = |lookup: FieldLookup| match lookup {
        FieldLookup::Found(owner, _) => owner,
        other => panic!("{other:?}"),
    };
    assert_eq!(
        owner(members.field("shapes.Square", "side")),
        "shapes.Square"
    );
    assert_eq!(
        owner(members.field("shapes.Square", "SIDES")),
        "shapes.Base",
        "the nearer one hides"
    );
    assert_eq!(
        members.field("shapes.Square", "hidden"),
        FieldLookup::NotFound,
        "private ones are not inherited"
    );
    assert_eq!(
        members.field("shapes.Both", "NAME"),
        FieldLookup::Ambiguous(vec!["shapes.Named".into(), "shapes.Labeled".into()])
    );

    let area: Vec<String> = members
        .methods("shapes.Square", "area")
        .into_iter()
        .map(|(o, _)| o)
        .collect();
    assert_eq!(
        area,
        ["shapes.Square"],
        "an override hides what it overrides"
    );
    let to_string: Vec<String> = members
        .methods("shapes.Square", "toString")
        .into_iter()
        .map(|(o, _)| o)
        .collect();
    assert_eq!(to_string, ["shapes.Base"]);
    assert_eq!(
        members.methods("shapes.Shape", "equals").len(),
        1,
        "from Object"
    );
    assert!(members.methods("shapes.Square", "secret").is_empty());
    assert!(
        members.methods("shapes.Square", "unit").is_empty(),
        "an interface's static methods stay its own"
    );
    assert_eq!(members.methods("shapes.Shape", "unit").len(), 1);
    assert_eq!(members.constructors("shapes.Base").len(), 1);
    assert!(
        members.methods("shapes.Square", "Square").is_empty(),
        "constructors are not methods"
    );
}

#[test]
fn names_in_a_class_see_the_member_types_it_inherits() {
    let set = set();
    let (tree, _) = ItemTree::parse(SHAPES, "Shape");
    let scope = FileScope::new(&tree, &set);
    let square = tree
        .types()
        .find(|(_, t)| t.name == "Square")
        .map(|(id, _)| id)
        .expect("Square");
    assert_eq!(
        scope.resolve("Node", Some(square), &[]),
        Resolution::Class("shapes.Base$Node".into())
    );
    assert_eq!(
        scope.resolve("Visitor", Some(square), &[]),
        Resolution::Class("shapes.Shape$Visitor".into())
    );
    assert_eq!(
        scope.resolve("Square.Node", None, &[]),
        Resolution::Class("shapes.Base$Node".into())
    );
    assert_eq!(scope.resolve("Node", None, &[]), Resolution::NotFound);
    assert!(set.class("shapes.Square").is_some());
}

#[test]
fn cycles_in_broken_code_end() {
    let mut set = ClassSet::new();
    let (tree, _) = ItemTree::parse("package c; class A extends B {} class B extends A {}", "A");
    set.add_sources(std::slice::from_ref(&tree));
    let members = Members::new(&set);
    assert_eq!(members.ancestors("c.A"), ["c.B"]);
    assert_eq!(members.member_type("c.A", "X"), None);
    let scope = FileScope::new(&tree, &set);
    let a = tree.top_level[0];
    assert_eq!(scope.resolve("X", Some(a), &[]), Resolution::NotFound);
}

#[test]
fn type_parameter_bounds_are_resolved() {
    let mut set = base();
    set.add_class("java.lang.Comparable");
    set.add_sources(&[ItemTree::parse(
        "package b; class Box<T extends Comparable<T>> { <U extends Number & Comparable<U>> U pick(U u) { return u; } } class Number {}",
        "Box",
    )
    .0]);
    let info = set.class("b.Box").expect("Box");
    let bound = |ty: &devforge_java_stubs::TypeRef| match ty {
        devforge_java_stubs::TypeRef::Class(c) => c.name.clone(),
        other => format!("{other:?}"),
    };
    assert_eq!(
        bound(&info.type_parameter_bounds[0][0]),
        "java.lang.Comparable"
    );
    let pick = &info
        .methods
        .iter()
        .find(|m| m.name == "pick")
        .expect("pick")
        .type_parameters[0];
    assert_eq!(
        pick.bounds.iter().map(bound).collect::<Vec<_>>(),
        ["b.Number", "java.lang.Comparable"]
    );
}
