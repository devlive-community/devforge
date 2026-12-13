//! Choosing the method a call invokes among those of its name (JLS 15.12.2), without
//! inferring type arguments: a method's and its class's type variables are taken as their
//! bounds' erasure, generics being left to later stages.
//!
//! The methods applicable by strict invocation (subtyping and primitive widening) are
//! looked for first, then by loose invocation (boxing and unboxing too), then by variable
//! arity. Among the applicable ones, the most specific is chosen: the one whose parameters
//! are each a subtype of every other's. Several equally specific, all abstract, are one
//! method inherited more than once; otherwise the call is ambiguous. An argument of an
//! unknown type fits every parameter, and with one the call is never called ambiguous: the
//! error is the argument's.

use devforge_java_resolve::ClassPath;
use devforge_java_stubs::{MethodStub, Modifiers};

use crate::system::{TypeSystem, TypeVars};
use crate::ty::Ty;

/// A method a call may invoke: the class declaring it, and the method.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub owner: String,
    pub method: MethodStub,
    /// The bounds of its class's type variables, by name.
    pub class_bounds: Vec<(String, Vec<Ty>)>,
}

/// How a chosen method is applicable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Strict,
    Loose,
    VariableArity,
}

/// What a call invokes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Overload {
    /// The index of the candidate chosen, and how it applies.
    Chosen(usize, Phase),
    /// More than one is most specific: their indexes.
    Ambiguous(Vec<usize>),
    /// None applies to the arguments.
    NotApplicable,
}

/// The candidate's parameter types, erased of type variables, and whether it is varargs.
fn parameters<C: ClassPath + ?Sized>(classes: &C, candidate: &Candidate) -> (Vec<Ty>, bool) {
    let mut vars = TypeVars::new();
    for (name, bounds) in &candidate.class_bounds {
        vars.declare(name, bounds.clone());
    }
    for parameter in &candidate.method.type_parameters {
        let bounds = parameter.bounds.iter().map(Ty::from_resolved).collect();
        vars.declare(&parameter.name, bounds);
    }
    let system = TypeSystem::new(classes, &vars);
    let types = candidate
        .method
        .parameters
        .iter()
        .map(|p| system.erasure(&Ty::from_resolved(&p.ty)))
        .collect();
    (types, candidate.method.modifiers.has(Modifiers::VARARGS))
}

/// The method of `candidates` a call with arguments of types `args` invokes.
pub fn resolve<C: ClassPath + ?Sized>(
    classes: &C,
    candidates: &[Candidate],
    args: &[Ty],
) -> Overload {
    let none = TypeVars::new();
    let system = TypeSystem::new(classes, &none);
    let signatures: Vec<(Vec<Ty>, bool)> =
        candidates.iter().map(|c| parameters(classes, c)).collect();
    let fits = |arg: &Ty, param: &Ty, loose: bool| {
        matches!(arg, Ty::Error)
            || if loose {
                system.is_assignable(arg, param)
            } else {
                system.is_subtype(arg, param)
            }
    };
    for phase in [Phase::Strict, Phase::Loose, Phase::VariableArity] {
        let applicable: Vec<usize> = signatures
            .iter()
            .enumerate()
            .filter(|(_, (params, varargs))| match phase {
                Phase::Strict | Phase::Loose => {
                    params.len() == args.len()
                        && args
                            .iter()
                            .zip(params)
                            .all(|(arg, param)| fits(arg, param, phase == Phase::Loose))
                }
                Phase::VariableArity => {
                    *varargs && !params.is_empty() && args.len() + 1 >= params.len() && {
                        let fixed = params.len() - 1;
                        let element = match &params[fixed] {
                            Ty::Array(element) => element.as_ref().clone(),
                            other => other.clone(),
                        };
                        args[..fixed]
                            .iter()
                            .zip(params)
                            .all(|(arg, param)| fits(arg, param, true))
                            && args[fixed..].iter().all(|arg| fits(arg, &element, true))
                    }
                }
            })
            .map(|(index, _)| index)
            .collect();
        if applicable.is_empty() {
            continue;
        }
        let arity = args.len();
        let more_specific = |a: usize, b: usize| -> bool {
            let (pa, va) = &signatures[a];
            let (pb, vb) = &signatures[b];
            if phase == Phase::VariableArity && *va && *vb {
                // Compare as if expanded to the call's arity.
                let expand = |params: &[Ty], at: usize| -> Option<Ty> {
                    let last = params.len().checked_sub(1)?;
                    if at < last {
                        Some(params[at].clone())
                    } else {
                        Some(match &params[last] {
                            Ty::Array(element) => element.as_ref().clone(),
                            other => other.clone(),
                        })
                    }
                };
                let count = arity.max(pa.len()).max(pb.len());
                (0..count).all(|at| match (expand(pa, at), expand(pb, at)) {
                    (Some(x), Some(y)) => system.is_subtype(&x, &y),
                    _ => false,
                })
            } else {
                pa.len() == pb.len() && pa.iter().zip(pb).all(|(x, y)| system.is_subtype(x, y))
            }
        };
        let maximal: Vec<usize> = applicable
            .iter()
            .copied()
            .filter(|&a| applicable.iter().all(|&b| a == b || more_specific(a, b)))
            .collect();
        // With an argument already in error, any applicable method is better than a second
        // error about the call.
        let erred = args.iter().any(|arg| matches!(arg, Ty::Error));
        return match maximal.as_slice() {
            [one] => Overload::Chosen(*one, phase),
            _ if erred => {
                Overload::Chosen(maximal.first().copied().unwrap_or(applicable[0]), phase)
            }
            [] => Overload::Ambiguous(applicable),
            several => {
                // One method inherited along several paths: the same signature, abstract.
                let concrete: Vec<usize> = several
                    .iter()
                    .copied()
                    .filter(|&i| !candidates[i].method.modifiers.has(Modifiers::ABSTRACT))
                    .collect();
                let same = several
                    .iter()
                    .all(|&i| signatures[i].0 == signatures[several[0]].0);
                match concrete.as_slice() {
                    [one] if same => Overload::Chosen(*one, phase),
                    [] if same => Overload::Chosen(several[0], phase),
                    _ => Overload::Ambiguous(several.to_vec()),
                }
            }
        };
    }
    Overload::NotApplicable
}

#[cfg(test)]
#[path = "overload_test.rs"]
mod tests;
