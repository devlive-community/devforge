use devforge_java_hir::ItemTree;
use devforge_java_resolve::ClassSet;

use crate::system::{TypeSystem, TypeVars};
use crate::ty::{Ty, TyArg};

fn classes() -> ClassSet {
    let mut set = ClassSet::new();
    set.add_sources(&[
        ItemTree::parse(
            "package java.lang;\n\
             public class Object {}\n\
             public abstract class Number {}\n\
             public final class Integer extends Number {}\n\
             public final class String {}",
            "Object",
        )
        .0,
        ItemTree::parse(
            "package java.util;\n\
             public interface Collection<E> { boolean add(E e); }\n\
             public interface List<E> extends Collection<E> { E get(int i); List<E> subList(int a, int b); }\n\
             public class ArrayList<E> implements List<E> {}\n\
             public interface Map<K, V> { V get(Object k); }\n\
             public class HashMap<K, V> implements Map<K, V> {}\n\
             public class Names implements List<String> {}\n\
             public class Swapped<A, B> implements Map<B, A> {}",
            "List",
        )
        .0,
    ]);
    set
}

fn of(name: &str, args: Vec<TyArg>) -> Ty {
    Ty::Class {
        name: name.into(),
        args,
        outer: None,
    }
}

fn t(ty: Ty) -> TyArg {
    TyArg::Type(ty)
}

fn string() -> Ty {
    Ty::class("java.lang.String")
}

fn integer() -> Ty {
    Ty::class("java.lang.Integer")
}

#[test]
fn a_parameterized_type_is_seen_as_its_supertypes_with_arguments_substituted() {
    let set = classes();
    let vars = TypeVars::new();
    let ts = TypeSystem::new(&set, &vars);
    let list = of("java.util.ArrayList", vec![t(string())]);
    assert_eq!(
        ts.as_super(&list, "java.util.Collection"),
        Some(of("java.util.Collection", vec![t(string())]))
    );
    assert_eq!(
        ts.as_super(&Ty::class("java.util.Names"), "java.util.Collection"),
        Some(of("java.util.Collection", vec![t(string())])),
        "a fixed argument of a non-generic class"
    );
    let swapped = of("java.util.Swapped", vec![t(string()), t(integer())]);
    assert_eq!(
        ts.as_super(&swapped, "java.util.Map"),
        Some(of("java.util.Map", vec![t(integer()), t(string())]))
    );
    assert_eq!(
        ts.as_super(&Ty::class("java.util.ArrayList"), "java.util.List"),
        Some(Ty::class("java.util.List")),
        "a raw type's supertypes are raw"
    );
    assert_eq!(ts.as_super(&list, "java.util.Map"), None);
    assert_eq!(ts.as_super(&list, "java.lang.Object"), Some(Ty::object()));
}

#[test]
fn arguments_are_contained_by_wildcards_and_subtyping_follows_them() {
    let set = classes();
    let vars = TypeVars::new();
    let ts = TypeSystem::new(&set, &vars);
    let list = |arg: TyArg| of("java.util.List", vec![arg]);
    let ints = of("java.util.ArrayList", vec![t(integer())]);
    assert!(ts.is_subtype(&ints, &list(t(integer()))));
    assert!(
        !ts.is_subtype(&ints, &list(t(Ty::class("java.lang.Number")))),
        "invariant"
    );
    assert!(ts.is_subtype(&ints, &list(TyArg::Extends(Ty::class("java.lang.Number")))));
    assert!(ts.is_subtype(&ints, &list(TyArg::Super(integer()))));
    assert!(!ts.is_subtype(&ints, &list(TyArg::Super(Ty::class("java.lang.Number")))));
    assert!(ts.is_subtype(&ints, &list(TyArg::Any)));
    assert!(ts.is_subtype(
        &list(TyArg::Extends(integer())),
        &list(TyArg::Extends(Ty::class("java.lang.Number")))
    ));
    assert!(
        ts.is_subtype(&ints, &Ty::class("java.util.Collection")),
        "to a raw supertype"
    );

    let raw = Ty::class("java.util.ArrayList");
    assert!(
        !ts.is_subtype(&raw, &list(t(string()))),
        "a raw type is no subtype of a parameterization"
    );
    assert!(
        ts.is_assignable(&raw, &list(t(string()))),
        "but converts to one, unchecked"
    );
}

#[test]
fn members_seen_from_a_parameterized_type_have_its_arguments() {
    let set = classes();
    let mut vars = TypeVars::new();
    vars.declare("E", vec![]);
    let ts = TypeSystem::new(&set, &vars);
    let element = Ty::Variable("E".into());
    let names = of("java.util.ArrayList", vec![t(string())]);
    assert_eq!(ts.member_type(&names, "java.util.List", &element), string());
    let sub = of("java.util.List", vec![t(element.clone())]);
    assert_eq!(
        ts.member_type(&names, "java.util.List", &sub),
        of("java.util.List", vec![t(string())])
    );
    let numbers = of(
        "java.util.List",
        vec![TyArg::Extends(Ty::class("java.lang.Number"))],
    );
    assert_eq!(
        ts.member_type(&numbers, "java.util.List", &element),
        Ty::class("java.lang.Number"),
        "a wildcard reads as its upper bound"
    );
    assert_eq!(
        ts.member_type(&numbers, "java.util.List", &sub),
        numbers,
        "and stays a wildcard as an argument"
    );
    assert_eq!(
        ts.member_type(
            &Ty::class("java.util.ArrayList"),
            "java.util.List",
            &element
        ),
        Ty::object(),
        "a raw receiver erases"
    );
    let map = of("java.util.HashMap", vec![t(string()), t(integer())]);
    assert_eq!(
        ts.member_type(&map, "java.util.Map", &Ty::Variable("V".into())),
        integer()
    );
}
