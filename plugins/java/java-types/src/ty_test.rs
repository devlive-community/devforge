use devforge_java_stubs::{ClassRef, Primitive, TypeArgument, TypeRef};

use super::{Ty, TyArg};

#[test]
fn resolved_references_become_types() {
    let written = TypeRef::Array(Box::new(TypeRef::Class(ClassRef {
        name: "java.util.Map".into(),
        arguments: vec![
            TypeArgument::Type(TypeRef::Variable("K".into())),
            TypeArgument::Super(TypeRef::Primitive(Primitive::Int)),
        ],
        outer: None,
    })));
    let ty = Ty::from_resolved(&written);
    assert_eq!(
        ty,
        Ty::array(Ty::Class {
            name: "java.util.Map".into(),
            args: vec![
                TyArg::Type(Ty::Variable("K".into())),
                TyArg::Super(Ty::Primitive(Primitive::Int))
            ],
            outer: None,
        })
    );
    assert_eq!(ty.to_string(), "java.util.Map<K, ? super int>[]");
    assert_eq!(Ty::from_resolved(&TypeRef::Unknown), Ty::Error);
}

#[test]
fn primitives_box_and_unbox() {
    assert_eq!(
        Ty::boxed(Primitive::Int),
        Some(Ty::class("java.lang.Integer"))
    );
    assert_eq!(Ty::boxed(Primitive::Void), None);
    assert_eq!(
        Ty::class("java.lang.Character").unboxed(),
        Some(Primitive::Char)
    );
    assert_eq!(Ty::class("java.lang.Void").unboxed(), None);
    assert_eq!(Ty::object().unboxed(), None);
    assert!(Ty::Primitive(Primitive::Int).is_numeric());
    assert!(!Ty::Primitive(Primitive::Boolean).is_numeric());
    assert!(!Ty::Primitive(Primitive::Void).is_primitive());
    assert!(Ty::Null.is_reference());
}
