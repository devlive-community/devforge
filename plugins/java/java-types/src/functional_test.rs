use devforge_java_hir::ItemTree;
use devforge_java_resolve::{ClassSet, Members};
use devforge_java_stubs::Primitive;

use crate::inference::Arg;
use crate::system::{TypeSystem, TypeVars};
use crate::ty::{Ty, TyArg};

fn classes() -> ClassSet {
    let mut set = ClassSet::new();
    set.add_sources(&[
        ItemTree::parse(
            "package java.lang;\n\
             public class Object { public boolean equals(Object o) { return false; } public String toString() { return null; } }\n\
             public abstract class Number {}\n\
             public final class Integer extends Number { public static int parseInt(String s) { return 0; } }\n\
             public final class String { public int length() { return 0; } public char charAt(int i) { return 0; } }\n\
             public interface Runnable { void run(); }",
            "Object",
        )
        .0,
        ItemTree::parse(
            "package java.util;\n\
             public interface Function<T, R> { R apply(T t); default <V> Function<T, V> andThen(Function<? super R, ? extends V> after) { return null; } }\n\
             public interface Comparator<T> { int compare(T a, T b); boolean equals(Object o); }\n\
             public interface Base<T> { void take(T t); }\n\
             public interface Narrow extends Base<String> { default void take(String s) {} void other(); }\n\
             public interface Two { void a(); void b(); }\n\
             public interface List<E> {}\n\
             public class ArrayList<E> implements List<E> { public ArrayList() {} }\n\
             public class Streams { public static <T, R> List<R> map(List<T> list, Function<? super T, ? extends R> f) { return null; } }",
            "Function",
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

fn string() -> Ty {
    Ty::class("java.lang.String")
}

#[test]
fn a_functional_interface_has_one_abstract_method_besides_objects() {
    let set = classes();
    let vars = TypeVars::new();
    let ts = TypeSystem::new(&set, &vars);
    let function = of(
        "java.util.Function",
        vec![
            TyArg::Super(string()),
            TyArg::Extends(Ty::class("java.lang.Integer")),
        ],
    );
    let found = ts.function_type(&function).expect("functional");
    assert_eq!(found.method, "apply");
    assert_eq!(
        found.parameters,
        [string()],
        "wildcards read as the types they bound"
    );
    assert_eq!(found.return_type, Ty::class("java.lang.Integer"));

    let comparator = ts
        .function_type(&of("java.util.Comparator", vec![TyArg::Type(string())]))
        .expect("equals is Object's");
    assert_eq!(comparator.parameters, [string(), string()]);
    assert_eq!(comparator.return_type, Ty::Primitive(Primitive::Int));

    let narrow = ts
        .function_type(&Ty::class("java.util.Narrow"))
        .expect("a default overrides take");
    assert_eq!(narrow.method, "other");
    assert!(ts.function_type(&Ty::class("java.util.Two")).is_none());
    assert!(ts.function_type(&string()).is_none(), "a class is not");
    assert_eq!(
        ts.function_type(&Ty::class("java.lang.Runnable"))
            .map(|f| f.return_type),
        Some(Ty::Primitive(Primitive::Void))
    );
}

#[test]
fn method_references_find_their_method() {
    let set = classes();
    let vars = TypeVars::new();
    let ts = TypeSystem::new(&set, &vars);
    let parse = ts
        .method_ref("java.lang.Integer", "parseInt", None, &[string()])
        .expect("static");
    assert_eq!(
        (parse.method.name.as_str(), parse.unbound),
        ("parseInt", false)
    );
    assert_eq!(parse.return_type, Ty::Primitive(Primitive::Int));

    let length = ts
        .method_ref("java.lang.String", "length", None, &[string()])
        .expect("unbound");
    assert!(length.unbound, "the first parameter is the receiver");
    assert_eq!(length.return_type, Ty::Primitive(Primitive::Int));

    let char_at = ts
        .method_ref(
            "java.lang.String",
            "charAt",
            Some(&string()),
            &[Ty::Primitive(Primitive::Int)],
        )
        .expect("bound");
    assert_eq!(char_at.return_type, Ty::Primitive(Primitive::Char));

    let made = ts
        .method_ref("java.util.ArrayList", "new", None, &[])
        .expect("constructor");
    assert_eq!(
        made.return_type,
        of("java.util.ArrayList", vec![TyArg::Type(Ty::object())])
    );
    assert!(
        ts.method_ref("java.lang.String", "missing", None, &[])
            .is_none()
    );
}

#[test]
fn a_lambda_argument_takes_its_types_from_inference_and_gives_back_its_result() {
    let set = classes();
    let vars = TypeVars::new();
    let ts = TypeSystem::new(&set, &vars);
    let map = Members::new(&set)
        .methods("java.util.Streams", "map")
        .into_iter()
        .next()
        .map(|(_, m)| m)
        .expect("map");
    let strings = of("java.util.List", vec![TyArg::Type(string())]);
    let mut seen = Vec::new();
    let inferred = ts.infer_poly(
        &map,
        "java.util.Streams",
        None,
        &[
            Arg::Expr(strings.clone()),
            Arg::Lambda {
                arity: 1,
                explicit: None,
            },
        ],
        None,
        &mut |index, params| {
            seen.push((index, params.to_vec()));
            // `s -> s.length()`, boxed as the function's result.
            Some(Ty::Primitive(Primitive::Int))
        },
    );
    assert_eq!(
        seen,
        [(1, vec![string()])],
        "the lambda's parameter is a String"
    );
    assert_eq!(
        inferred.return_type,
        of(
            "java.util.List",
            vec![TyArg::Type(Ty::class("java.lang.Integer"))]
        )
    );
    assert!(inferred.sound);

    let wrong = ts.infer_poly(
        &map,
        "java.util.Streams",
        None,
        &[
            Arg::Expr(strings),
            Arg::Lambda {
                arity: 2,
                explicit: None,
            },
        ],
        None,
        &mut |_, _| None,
    );
    assert!(!wrong.sound, "a lambda of two parameters is no Function");
}
