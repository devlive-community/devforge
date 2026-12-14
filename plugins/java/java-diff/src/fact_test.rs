use devforge_java_stubs::{ClassRef, Primitive, TypeArgument, TypeRef};

use super::{Fact, parse, render};

#[test]
fn lines_parse_into_facts() {
    let facts = parse("/a/B.java\tdecl\ta.B#f\tint\n\n/a/B.java\tname\t12\t3\nbroken\tline\n");
    assert_eq!(
        facts,
        [
            Fact::new("/a/B.java", "decl", "a.B#f", "int"),
            Fact::new("/a/B.java", "name", "12", "3"),
        ]
    );
}

#[test]
fn a_value_keeps_its_tabs() {
    let facts = parse("f\tdecl\tk\ta\tb\n");
    assert_eq!(facts[0].value, "a\tb");
}

fn class(name: &str, arguments: Vec<TypeArgument>) -> TypeRef {
    TypeRef::Class(ClassRef {
        name: name.into(),
        arguments,
        outer: None,
    })
}

#[test]
fn types_render_with_binary_names_and_their_own_arguments() {
    let entry = class(
        "java.util.Map$Entry",
        vec![
            TypeArgument::Type(TypeRef::Variable("K".into())),
            TypeArgument::Extends(class("java.lang.Number", vec![])),
        ],
    );
    assert_eq!(
        render(&entry),
        "java.util.Map$Entry<K,? extends java.lang.Number>"
    );
    let list = class(
        "java.util.List",
        vec![
            TypeArgument::Any,
            TypeArgument::Super(TypeRef::Primitive(Primitive::Int)),
        ],
    );
    assert_eq!(render(&list), "java.util.List<?,? super int>");
    let grid = TypeRef::Array(Box::new(TypeRef::Array(Box::new(TypeRef::Primitive(
        Primitive::Double,
    )))));
    assert_eq!(render(&grid), "double[][]");
    assert_eq!(render(&TypeRef::Unknown), "!");
}

#[test]
fn an_outer_class_s_arguments_are_left_out() {
    let inner = TypeRef::Class(ClassRef {
        name: "a.Outer$Inner".into(),
        arguments: vec![],
        outer: Some(Box::new(ClassRef {
            name: "a.Outer".into(),
            arguments: vec![TypeArgument::Any],
            outer: None,
        })),
    });
    assert_eq!(render(&inner), "a.Outer$Inner");
}
