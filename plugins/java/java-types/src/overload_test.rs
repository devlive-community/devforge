use devforge_java_hir::ItemTree;
use devforge_java_resolve::{ClassSet, Members};
use devforge_java_stubs::Primitive;

use super::{Candidate, Overload, Phase, resolve};
use crate::ty::Ty;

fn classes() -> ClassSet {
    let mut set = ClassSet::new();
    set.add_sources(&[
        ItemTree::parse(
            "package java.lang;\n\
             public class Object {}\n\
             public abstract class Number {}\n\
             public final class Integer extends Number {}\n\
             public final class Long extends Number {}\n\
             public final class String implements CharSequence {}\n\
             public interface CharSequence {}",
            "Object",
        )
        .0,
        ItemTree::parse(
            "package demo;\n\
             class Calls {\n\
               void a(int x) {} void a(long x) {} void a(Integer x) {} void a(Object x) {}\n\
               void b(long x) {} void b(Integer x) {}\n\
               void c(Object... xs) {} void c(String s, Object... xs) {}\n\
               void d(Integer x, Number y) {} void d(Number x, Integer y) {}\n\
               <T extends Number> void e(T t) {} void e(String s) {}\n\
               void f(int... xs) {}\n\
             }\n\
             interface Left { void g(); } interface Right { void g(); } abstract class Both implements Left, Right {}",
            "Calls",
        )
        .0,
    ]);
    set
}

fn candidates(set: &ClassSet, class: &str, name: &str) -> Vec<Candidate> {
    Members::new(set)
        .methods(class, name)
        .into_iter()
        .map(|(owner, method)| Candidate {
            owner,
            method,
            class_bounds: Vec::new(),
        })
        .collect()
}

/// The parameter types written of the candidate chosen.
fn chosen(set: &ClassSet, name: &str, args: &[Ty]) -> Option<(String, Phase)> {
    let found = candidates(set, "demo.Calls", name);
    match resolve(set, &found, args) {
        Overload::Chosen(index, phase) => {
            let params: Vec<String> = found[index]
                .method
                .parameters
                .iter()
                .map(|p| Ty::from_resolved(&p.ty).to_string())
                .collect();
            Some((params.join(","), phase))
        }
        _ => None,
    }
}

fn int() -> Ty {
    Ty::Primitive(Primitive::Int)
}

#[test]
fn the_phases_choose_widening_before_boxing_before_varargs() {
    let set = classes();
    let s = |params: &str, phase| Some((params.to_string(), phase));
    assert_eq!(
        chosen(&set, "a", &[int()]),
        s("int", Phase::Strict),
        "exact"
    );
    assert_eq!(
        chosen(&set, "a", &[Ty::Primitive(Primitive::Short)]),
        s("int", Phase::Strict),
        "widening, most specific"
    );
    assert_eq!(
        chosen(&set, "b", &[int()]),
        s("long", Phase::Strict),
        "widening before boxing"
    );
    assert_eq!(
        chosen(&set, "a", &[Ty::class("java.lang.Integer")]),
        s("java.lang.Integer", Phase::Strict)
    );
    assert_eq!(
        chosen(&set, "a", &[Ty::class("java.lang.String")]),
        s("java.lang.Object", Phase::Strict)
    );
    assert_eq!(
        chosen(&set, "b", &[Ty::class("java.lang.Integer")]),
        s("java.lang.Integer", Phase::Strict)
    );
    assert_eq!(
        chosen(&set, "c", &[]),
        s("java.lang.Object[]", Phase::VariableArity)
    );
    assert_eq!(
        chosen(&set, "c", &[Ty::class("java.lang.String"), int()]),
        s("java.lang.String,java.lang.Object[]", Phase::VariableArity),
        "the more specific varargs method"
    );
    assert_eq!(
        chosen(&set, "f", &[int(), Ty::Primitive(Primitive::Byte)]),
        s("int[]", Phase::VariableArity)
    );
    assert_eq!(
        chosen(&set, "f", &[Ty::array(int())]),
        s("int[]", Phase::Strict),
        "an array for the varargs"
    );
}

#[test]
fn ambiguity_errors_type_variables_and_inherited_abstract_methods() {
    let set = classes();
    let integer = Ty::class("java.lang.Integer");
    let found = candidates(&set, "demo.Calls", "d");
    assert!(
        matches!(resolve(&set, &found, &[integer.clone(), integer.clone()]), Overload::Ambiguous(ref both) if both.len() == 2)
    );
    assert_eq!(
        resolve(&set, &found, &[Ty::class("java.lang.String"), integer]),
        Overload::NotApplicable
    );

    assert!(
        chosen(&set, "a", &[Ty::Error]).is_some(),
        "an unknown argument fits every one, and makes no second error"
    );
    assert_eq!(
        chosen(&set, "e", &[Ty::class("java.lang.Long")]).map(|c| c.0),
        Some("T".to_string()),
        "a type variable as its bound"
    );
    assert_eq!(
        chosen(&set, "e", &[Ty::class("java.lang.String")]).map(|c| c.0),
        Some("java.lang.String".to_string())
    );

    let inherited = candidates(&set, "demo.Both", "g");
    assert_eq!(inherited.len(), 1, "the same signature once");
    assert!(matches!(
        resolve(&set, &inherited, &[]),
        Overload::Chosen(0, Phase::Strict)
    ));
}
