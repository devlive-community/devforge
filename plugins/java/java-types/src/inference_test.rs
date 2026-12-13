use devforge_java_hir::ItemTree;
use devforge_java_resolve::{ClassSet, Members};
use devforge_java_stubs::{MethodStub, Modifiers, Primitive};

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
             public final class String implements Comparable<String> {}",
            "Object",
        )
        .0,
        ItemTree::parse(
            "package java.util;\n\
             public interface Collection<E> {}\n\
             public interface List<E> extends Collection<E> { <R> List<R> mapped(Function<? super E, ? extends R> f); E first(); }\n\
             public class ArrayList<E> implements List<E> { public ArrayList() {} public ArrayList(Collection<? extends E> c) {} }\n\
             public interface Map<K, V> {}\n\
             public class HashMap<K, V> implements Map<K, V> { public HashMap(Map<? extends K, ? extends V> m) {} }\n\
             public interface Function<T, R> {}\n\
             public class Collections {\n\
               public static <T> List<T> asList(T... a) { return null; }\n\
               public static <T> List<T> emptyList() { return null; }\n\
               public static <T extends Comparable<T>> T max(Collection<? extends T> c) { return null; }\n\
               public static <T> T id(T t) { return t; }\n\
               public static <K, V> Map<K, V> of(K k, V v) { return null; }\n\
               public static <T extends Number> T num(T t) { return t; }\n\
             }",
            "List",
        )
        .0,
    ]);
    set
}

fn of(name: &str, args: Vec<Ty>) -> Ty {
    Ty::Class {
        name: name.into(),
        args: args.into_iter().map(TyArg::Type).collect(),
        outer: None,
    }
}

fn string() -> Ty {
    Ty::class("java.lang.String")
}

fn method(set: &ClassSet, class: &str, name: &str) -> MethodStub {
    Members::new(set)
        .methods(class, name)
        .into_iter()
        .next()
        .map(|(_, m)| m)
        .unwrap_or_else(|| panic!("no {name}"))
}

const UTIL: &str = "java.util.Collections";

#[test]
fn type_arguments_come_from_the_arguments() {
    let set = classes();
    let vars = TypeVars::new();
    let ts = TypeSystem::new(&set, &vars);
    let infer =
        |name: &str, args: &[Ty]| ts.infer(&method(&set, UTIL, name), UTIL, None, args, None);

    let list = infer("asList", &[string(), string()]);
    assert_eq!(list.return_type, of("java.util.List", vec![string()]));
    assert!(list.sound);

    let mixed = infer(
        "asList",
        &[Ty::class("java.lang.Integer"), Ty::class("java.lang.Long")],
    );
    assert_eq!(
        mixed.return_type,
        of(
            "java.util.List",
            vec![Ty::Intersection(vec![
                Ty::class("java.lang.Number"),
                Ty::Class {
                    name: "java.lang.Comparable".into(),
                    args: vec![TyArg::Any],
                    outer: None
                },
            ])]
        ),
        "the least upper bound of the two"
    );

    let boxed = infer("id", &[Ty::Primitive(Primitive::Int)]);
    assert_eq!(
        boxed.return_type,
        Ty::class("java.lang.Integer"),
        "a primitive boxes"
    );

    let pair = infer("of", &[string(), Ty::Primitive(Primitive::Long)]);
    assert_eq!(
        pair.return_type,
        of("java.util.Map", vec![string(), Ty::class("java.lang.Long")])
    );

    let strings = of("java.util.ArrayList", vec![string()]);
    let max = infer("max", &[strings]);
    assert_eq!(
        max.return_type,
        string(),
        "through ? extends T and T extends Comparable<T>"
    );
    assert!(max.sound);

    let wrong = infer("num", &[string()]);
    assert!(!wrong.sound, "a String is no Number");
}

#[test]
fn the_target_type_fills_in_what_the_arguments_leave_out() {
    let set = classes();
    let vars = TypeVars::new();
    let ts = TypeSystem::new(&set, &vars);
    let empty = method(&set, UTIL, "emptyList");
    let target = of("java.util.List", vec![string()]);
    assert_eq!(
        ts.infer(&empty, UTIL, None, &[], Some(&target)).return_type,
        target
    );
    assert_eq!(
        ts.infer(&empty, UTIL, None, &[], None).return_type,
        of("java.util.List", vec![Ty::object()]),
        "nothing to go by: the bound"
    );
}

#[test]
fn a_receivers_arguments_and_diamonds() {
    let set = classes();
    let vars = TypeVars::new();
    let ts = TypeSystem::new(&set, &vars);
    let receiver = of("java.util.ArrayList", vec![string()]);
    let first = method(&set, "java.util.List", "first");
    assert_eq!(
        ts.infer(&first, "java.util.List", Some(&receiver), &[], None)
            .return_type,
        string()
    );
    let mapped = method(&set, "java.util.List", "mapped");
    let unknown_lambda = ts.infer(
        &mapped,
        "java.util.List",
        Some(&receiver),
        &[Ty::Error],
        None,
    );
    assert_eq!(unknown_lambda.parameters.len(), 1);
    assert!(
        unknown_lambda.sound,
        "an argument not known yet makes no error"
    );

    let constructors = Members::new(&set).constructors("java.util.ArrayList");
    let plain = constructors
        .iter()
        .find(|c| c.parameters.is_empty())
        .expect("ArrayList()");
    let target = of("java.util.List", vec![string()]);
    assert_eq!(
        ts.infer_diamond("java.util.ArrayList", plain, &[], Some(&target))
            .return_type,
        of("java.util.ArrayList", vec![string()])
    );
    let copy = Members::new(&set)
        .constructors("java.util.HashMap")
        .into_iter()
        .next()
        .expect("HashMap(Map)");
    let source = of(
        "java.util.HashMap",
        vec![string(), Ty::class("java.lang.Integer")],
    );
    assert_eq!(
        ts.infer_diamond("java.util.HashMap", &copy, &[source], None)
            .return_type,
        of(
            "java.util.HashMap",
            vec![string(), Ty::class("java.lang.Integer")]
        )
    );
    assert!(copy.modifiers.has(Modifiers::CONSTRUCTOR));
}
