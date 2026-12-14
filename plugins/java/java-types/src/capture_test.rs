use devforge_java_hir::ItemTree;
use devforge_java_resolve::ClassSet;
use devforge_java_stubs::Primitive;

use crate::system::{TypeSystem, TypeVars};
use crate::ty::{Ty, TyArg};

fn classes() -> ClassSet {
    let mut set = ClassSet::new();
    set.add_sources(&[
        ItemTree::parse(
            "package java.lang;\n\
             public class Object {}\n\
             public interface Comparable<T> {}\n\
             public abstract class Number {}\n\
             public final class Integer extends Number implements Comparable<Integer> {}\n\
             public final class Long extends Number implements Comparable<Long> {}\n\
             public final class Boolean {}",
            "Object",
        )
        .0,
        ItemTree::parse(
            "package java.util; public interface List<E> { boolean add(E e); E get(int i); }",
            "List",
        )
        .0,
    ]);
    set
}

fn list(arg: TyArg) -> Ty {
    Ty::Class {
        name: "java.util.List".into(),
        args: vec![arg],
        outer: None,
    }
}

fn integer() -> Ty {
    Ty::class("java.lang.Integer")
}

fn number() -> Ty {
    Ty::class("java.lang.Number")
}

fn p(p: Primitive) -> Ty {
    Ty::Primitive(p)
}

#[test]
fn a_captured_wildcard_takes_what_its_bounds_allow() {
    let set = classes();
    let vars = TypeVars::new();
    let ts = TypeSystem::new(&set, &vars);
    let element = Ty::Variable("E".into());

    let sink = ts.capture(&list(TyArg::Super(integer())));
    let add = ts.member_type(&sink, "java.util.List", &element);
    assert!(matches!(add, Ty::Captured(_)), "{add}");
    assert!(
        ts.is_assignable(&integer(), &add),
        "an Integer goes into a List<? super Integer>"
    );
    assert!(!ts.is_assignable(&number(), &add));
    assert!(ts.is_assignable(&Ty::Null, &add));

    let source = ts.capture(&list(TyArg::Extends(number())));
    let read = ts.member_type(&source, "java.util.List", &element);
    assert!(
        !ts.is_assignable(&integer(), &read),
        "nothing goes into a List<? extends Number>"
    );
    assert!(
        ts.is_assignable(&read, &number()),
        "what comes out is a Number"
    );
    assert_eq!(ts.erasure(&read), number());

    let plain = list(TyArg::Type(integer()));
    assert_eq!(ts.capture(&plain), plain, "no wildcard, nothing to capture");
    assert!(
        ts.capture(&list(TyArg::Any))
            .to_string()
            .contains("capture#")
    );
}

#[test]
fn var_projects_captures_back_to_wildcards() {
    let set = classes();
    let vars = TypeVars::new();
    let ts = TypeSystem::new(&set, &vars);
    let captured = ts.capture(&list(TyArg::Extends(number())));
    assert_eq!(ts.var_type(&captured), Some(list(TyArg::Extends(number()))));
    let sink = ts.capture(&list(TyArg::Super(integer())));
    assert_eq!(ts.var_type(&sink), Some(list(TyArg::Super(integer()))));
    let read = ts.member_type(&captured, "java.util.List", &Ty::Variable("E".into()));
    assert_eq!(
        ts.var_type(&read),
        Some(number()),
        "a captured type stands for its bound"
    );
    assert_eq!(ts.var_type(&Ty::Null), None);
    assert_eq!(ts.var_type(&p(Primitive::Void)), None);
    assert_eq!(ts.var_type(&p(Primitive::Int)), Some(p(Primitive::Int)));
}

#[test]
fn conditional_and_switch_expressions_have_a_common_type() {
    let set = classes();
    let vars = TypeVars::new();
    let ts = TypeSystem::new(&set, &vars);
    assert_eq!(
        ts.conditional_type(&p(Primitive::Int), &integer()),
        p(Primitive::Int)
    );
    assert_eq!(
        ts.conditional_type(&p(Primitive::Int), &p(Primitive::Long)),
        p(Primitive::Long)
    );
    assert_eq!(
        ts.conditional_type(&p(Primitive::Boolean), &Ty::class("java.lang.Boolean")),
        p(Primitive::Boolean)
    );
    assert_eq!(
        ts.conditional_type(&Ty::Null, &p(Primitive::Int)),
        integer(),
        "null and int: Integer"
    );
    assert_eq!(ts.conditional_type(&Ty::Null, &number()), number());
    assert_eq!(
        ts.conditional_type(&integer(), &Ty::class("java.lang.Long")),
        p(Primitive::Long),
        "boxed numbers are a numeric conditional: promoted"
    );
    assert_eq!(
        ts.common_type(&[
            p(Primitive::Byte),
            p(Primitive::Short),
            p(Primitive::Double)
        ]),
        p(Primitive::Double)
    );
    assert_eq!(
        ts.common_type(&[Ty::Error, number()]),
        number(),
        "an error arm adds nothing"
    );
    assert_eq!(ts.glb(&integer(), &number()), integer());
}
