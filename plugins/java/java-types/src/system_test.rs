use devforge_java_hir::ItemTree;
use devforge_java_resolve::ClassSet;
use devforge_java_stubs::Primitive;

use super::{TypeSystem, TypeVars, widens};
use crate::ty::{Ty, TyArg};

fn classes() -> ClassSet {
    let mut set = ClassSet::new();
    set.add_sources(&[
        ItemTree::parse(
            "package java.lang;\n\
             public class Object {}\n\
             public final class Integer extends Number implements Comparable<Integer> {}\n\
             public abstract class Number implements java.io.Serializable {}\n\
             public final class Long extends Number {}\n\
             public final class Character {}\n\
             public final class String implements CharSequence, Comparable<String> {}\n\
             public interface CharSequence {}\n\
             public interface Comparable<T> {}\n\
             public interface Cloneable {}",
            "Object",
        )
        .0,
        ItemTree::parse("package java.io; public interface Serializable {}", "Serializable").0,
        ItemTree::parse(
            "package java.util; public interface Collection<E> {} public interface List<E> extends Collection<E> {} public class ArrayList<E> implements List<E>, java.io.Serializable {}",
            "List",
        )
        .0,
    ]);
    set
}

fn p(p: Primitive) -> Ty {
    Ty::Primitive(p)
}

#[test]
fn primitives_widen_in_order() {
    use Primitive::*;
    assert!(widens(Byte, Short) && widens(Byte, Int) && widens(Short, Long) && widens(Int, Double));
    assert!(widens(Char, Int) && widens(Char, Float));
    assert!(!widens(Byte, Char) && !widens(Short, Char) && !widens(Char, Short));
    assert!(!widens(Long, Int) && !widens(Double, Float) && !widens(Boolean, Int));
    assert!(
        widens(Long, Float),
        "long widens to float, losing precision"
    );
}

#[test]
fn classes_arrays_null_and_variables_are_subtypes_as_declared() {
    let set = classes();
    let mut vars = TypeVars::new();
    vars.declare("T", vec![Ty::class("java.lang.Number")]);
    vars.declare("U", vec![]);
    vars.declare("S", vec![Ty::Variable("T".into())]);
    let ts = TypeSystem::new(&set, &vars);
    let list = Ty::Class {
        name: "java.util.List".into(),
        args: vec![TyArg::Type(Ty::class("java.lang.String"))],
        outer: None,
    };
    assert!(
        !ts.is_subtype(&Ty::class("java.util.ArrayList"), &list),
        "a raw type is no subtype of a parameterization"
    );
    assert!(
        ts.is_assignable(&Ty::class("java.util.ArrayList"), &list),
        "it converts unchecked"
    );
    assert!(ts.is_subtype(
        &Ty::class("java.util.ArrayList"),
        &Ty::class("java.util.Collection")
    ));
    assert!(ts.is_subtype(
        &Ty::class("java.lang.Integer"),
        &Ty::class("java.io.Serializable")
    ));
    assert!(
        ts.is_subtype(&Ty::class("java.util.List"), &Ty::object()),
        "an interface is an Object"
    );
    assert!(!ts.is_subtype(
        &Ty::class("java.lang.Number"),
        &Ty::class("java.lang.Integer")
    ));

    assert!(ts.is_subtype(
        &Ty::array(Ty::class("java.lang.Integer")),
        &Ty::array(Ty::class("java.lang.Number"))
    ));
    assert!(
        !ts.is_subtype(
            &Ty::array(p(Primitive::Int)),
            &Ty::array(p(Primitive::Long))
        ),
        "no covariance for primitives"
    );
    assert!(ts.is_subtype(
        &Ty::array(p(Primitive::Int)),
        &Ty::class("java.lang.Cloneable")
    ));
    assert!(!ts.is_subtype(
        &Ty::array(p(Primitive::Int)),
        &Ty::class("java.lang.Number")
    ));

    assert!(ts.is_subtype(&Ty::Null, &Ty::class("java.lang.String")));
    assert!(ts.is_subtype(&Ty::Null, &Ty::array(p(Primitive::Int))));
    assert!(!ts.is_subtype(&Ty::Null, &p(Primitive::Int)));

    assert!(ts.is_subtype(&Ty::Variable("T".into()), &Ty::class("java.lang.Number")));
    assert!(
        ts.is_subtype(
            &Ty::Variable("S".into()),
            &Ty::class("java.io.Serializable")
        ),
        "through T"
    );
    assert!(ts.is_subtype(&Ty::Variable("U".into()), &Ty::object()));
    assert!(!ts.is_subtype(&Ty::class("java.lang.Integer"), &Ty::Variable("T".into())));
    assert!(
        ts.is_subtype(&Ty::Error, &p(Primitive::Int)),
        "an error converts to anything"
    );

    let both = Ty::Intersection(vec![
        Ty::class("java.lang.CharSequence"),
        Ty::class("java.lang.Comparable"),
    ]);
    assert!(ts.is_subtype(&Ty::class("java.lang.String"), &both));
    assert!(!ts.is_subtype(&Ty::class("java.lang.Integer"), &both));
}

#[test]
fn assignment_boxes_unboxes_and_widens() {
    let set = classes();
    let mut vars = TypeVars::new();
    vars.declare("N", vec![Ty::class("java.lang.Integer")]);
    let ts = TypeSystem::new(&set, &vars);
    let integer = Ty::class("java.lang.Integer");
    assert!(ts.is_assignable(&p(Primitive::Int), &integer));
    assert!(
        ts.is_assignable(&p(Primitive::Int), &Ty::class("java.lang.Number")),
        "boxing then widening"
    );
    assert!(ts.is_assignable(&p(Primitive::Int), &Ty::object()));
    assert!(
        !ts.is_assignable(&p(Primitive::Int), &Ty::class("java.lang.Long")),
        "no widening then boxing"
    );
    assert!(ts.is_assignable(&integer, &p(Primitive::Int)));
    assert!(
        ts.is_assignable(&integer, &p(Primitive::Long)),
        "unboxing then widening"
    );
    assert!(!ts.is_assignable(&integer, &p(Primitive::Short)));
    assert!(
        ts.is_assignable(&Ty::Variable("N".into()), &p(Primitive::Int)),
        "a variable bounded by a box"
    );
    assert!(!ts.is_assignable(&Ty::class("java.lang.String"), &p(Primitive::Int)));
    assert!(!ts.is_assignable(&p(Primitive::Long), &p(Primitive::Int)));
}

#[test]
fn erasure_promotion_and_reifiability() {
    let set = classes();
    let mut vars = TypeVars::new();
    vars.declare(
        "T",
        vec![
            Ty::class("java.lang.Comparable"),
            Ty::class("java.io.Serializable"),
        ],
    );
    vars.declare("U", vec![]);
    let ts = TypeSystem::new(&set, &vars);
    let list_t = Ty::Class {
        name: "java.util.List".into(),
        args: vec![TyArg::Type(Ty::Variable("T".into()))],
        outer: None,
    };
    assert_eq!(ts.erasure(&list_t), Ty::class("java.util.List"));
    assert_eq!(
        ts.erasure(&Ty::Variable("T".into())),
        Ty::class("java.lang.Comparable"),
        "the first bound"
    );
    assert_eq!(
        ts.erasure(&Ty::array(Ty::Variable("U".into()))),
        Ty::array(Ty::object())
    );

    assert_eq!(
        ts.binary_promotion(&p(Primitive::Byte), &p(Primitive::Short)),
        Some(Primitive::Int)
    );
    assert_eq!(
        ts.binary_promotion(&Ty::class("java.lang.Long"), &p(Primitive::Int)),
        Some(Primitive::Long)
    );
    assert_eq!(
        ts.binary_promotion(&p(Primitive::Float), &p(Primitive::Long)),
        Some(Primitive::Float)
    );
    assert_eq!(
        ts.binary_promotion(&p(Primitive::Boolean), &p(Primitive::Int)),
        None
    );
    assert_eq!(
        ts.unary_promotion(&p(Primitive::Char)),
        Some(Primitive::Int)
    );
    assert_eq!(
        ts.unary_promotion(&p(Primitive::Double)),
        Some(Primitive::Double)
    );

    assert!(ts.is_reifiable(&Ty::class("java.util.List")));
    assert!(!ts.is_reifiable(&list_t));
    let wildcard = Ty::Class {
        name: "java.util.List".into(),
        args: vec![TyArg::Any],
        outer: None,
    };
    assert!(ts.is_reifiable(&Ty::array(wildcard)));
}
