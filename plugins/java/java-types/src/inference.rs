//! Type inference of a generic method's invocation (JLS 18), for the common cases: the type
//! arguments a call leaves out are worked out from its arguments and, in an assignment or
//! return, from the type it is meant to have.
//!
//! Each type parameter of the method is an inference variable. The arguments' compatibility
//! with the parameters is reduced to bounds on the variables (JLS 18.2): a variable below or
//! above a type, or equal to one; class types are compared as the subtype's view of the
//! supertype's class, argument by argument (a type is equal, `? extends T` bounds from above,
//! `? super T` from below). A variable resolved to a type is put in the other bounds
//! (incorporation, JLS 18.3, the part that matters here). A variable is then resolved
//! (JLS 18.4) to the least upper bound of its lower bounds, else to its upper bounds, else to
//! its declared bound.
//!
//! Inference has a budget: past it, or when bounds contradict each other, the variables left
//! are [`Ty::Error`], so a call never stalls and one error makes no others.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use devforge_java_resolve::ClassPath;
use devforge_java_stubs::{MethodStub, Modifiers};

use crate::generics::Substitution;
use crate::system::TypeSystem;
use crate::ty::{Ty, TyArg};

/// Constraints reduced, at most, for one invocation.
const MAX_STEPS: usize = 2_000;

/// An argument of an invocation, as inference sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Arg {
    /// An expression of a known type (`Ty::Error` when not known).
    Expr(Ty),
    /// A lambda with `arity` parameters, their types when written (`(String s) -> ...`).
    Lambda {
        arity: usize,
        explicit: Option<Vec<Ty>>,
    },
    /// A method reference, or a lambda's body, typed only once its parameter types are known.
    MethodRef,
}

/// An invocation as inference takes it: the variables to infer with their declared bounds, the
/// parameter types and the invocation's type, the variables in them.
struct Invocation {
    declared: Vec<(String, Vec<Ty>)>,
    parameters: Vec<Ty>,
    varargs: bool,
    result: Ty,
}

/// What inference found for one invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inferred {
    /// Each type parameter of the method with the type it stands for.
    pub type_args: BTreeMap<String, Ty>,
    /// The parameter types with the type arguments in them.
    pub parameters: Vec<Ty>,
    /// The type of the invocation.
    pub return_type: Ty,
    /// Whether the bounds were all met; false when they contradict or the budget ran out.
    pub sound: bool,
}

#[derive(Debug, Default, Clone)]
struct Bounds {
    lower: Vec<Ty>,
    upper: Vec<Ty>,
    equal: Vec<Ty>,
}

/// The state of one inference.
struct Inference<'s, 'a, C: ClassPath + ?Sized> {
    system: &'s TypeSystem<'a, C>,
    vars: BTreeSet<String>,
    bounds: HashMap<String, Bounds>,
    steps: usize,
    sound: bool,
}

// Cloned to resolve tentatively; the class path is only borrowed, so it need not be `Clone`.
impl<C: ClassPath + ?Sized> Clone for Inference<'_, '_, C> {
    fn clone(&self) -> Self {
        Self {
            system: self.system,
            vars: self.vars.clone(),
            bounds: self.bounds.clone(),
            steps: self.steps,
            sound: self.sound,
        }
    }
}

/// A type that names no inference variable.
fn proper(ty: &Ty, vars: &BTreeSet<String>) -> bool {
    match ty {
        Ty::Variable(name) => !vars.contains(name),
        Ty::Class { args, outer, .. } => {
            args.iter().all(|a| match a {
                TyArg::Type(t) | TyArg::Extends(t) | TyArg::Super(t) => proper(t, vars),
                TyArg::Any => true,
            }) && outer.as_ref().is_none_or(|o| proper(o, vars))
        }
        Ty::Array(element) => proper(element, vars),
        Ty::Intersection(types) => types.iter().all(|t| proper(t, vars)),
        _ => true,
    }
}

impl<C: ClassPath + ?Sized> Inference<'_, '_, C> {
    fn var(&self, ty: &Ty) -> Option<String> {
        match ty {
            Ty::Variable(name) if self.vars.contains(name) => Some(name.clone()),
            _ => None,
        }
    }

    fn spend(&mut self) -> bool {
        self.steps += 1;
        if self.steps > MAX_STEPS {
            self.sound = false;
        }
        self.steps <= MAX_STEPS
    }

    /// ‹`expr` → `target`›: a value of type `expr` in a loose invocation context.
    fn compatible(&mut self, expr: &Ty, target: &Ty) {
        if !self.spend() || matches!(expr, Ty::Error) || matches!(target, Ty::Error) {
            return;
        }
        match (expr, target) {
            (Ty::Primitive(p), _) if !target.is_primitive() => {
                if let Some(boxed) = Ty::boxed(*p) {
                    self.subtype(&boxed, target);
                }
            }
            (_, Ty::Primitive(p)) if !expr.is_primitive() => {
                if let Some(boxed) = Ty::boxed(*p) {
                    self.subtype(expr, &boxed);
                }
            }
            _ => self.subtype(expr, target),
        }
    }

    /// ‹`sub` <: `sup`›.
    fn subtype(&mut self, sub: &Ty, sup: &Ty) {
        if !self.spend() || matches!(sub, Ty::Error) || matches!(sup, Ty::Error) {
            return;
        }
        if let Some(v) = self.var(sup) {
            self.bounds.entry(v).or_default().lower.push(sub.clone());
            return;
        }
        if let Some(v) = self.var(sub) {
            self.bounds.entry(v).or_default().upper.push(sup.clone());
            return;
        }
        if proper(sub, &self.vars) && proper(sup, &self.vars) {
            if !self.system.is_subtype(sub, sup) && !self.system.is_assignable(sub, sup) {
                self.sound = false;
            }
            return;
        }
        match (sub, sup) {
            (Ty::Class { .. }, Ty::Class { name, args, .. }) => {
                if args.is_empty() {
                    return;
                }
                match self.system.as_super(sub, name) {
                    Some(Ty::Class { args: found, .. }) if found.len() == args.len() => {
                        for (outer, inner) in args.iter().zip(&found) {
                            self.contained(inner, outer);
                        }
                    }
                    // A raw view converts unchecked: nothing more to learn.
                    Some(Ty::Class { .. }) => {}
                    _ => self.sound = false,
                }
            }
            (Ty::Array(a), Ty::Array(b)) => self.subtype(a, b),
            (Ty::Null, _) => {}
            (Ty::Variable(_), _) | (Ty::Intersection(_), _) => {
                // A proper variable's bounds or an intersection: as far as their first types go.
                let first = match sub {
                    Ty::Variable(name) => self
                        .system
                        .vars
                        .bounds(name)
                        .and_then(|b| b.first().cloned())
                        .unwrap_or_else(Ty::object),
                    Ty::Intersection(types) => types.first().cloned().unwrap_or_else(Ty::object),
                    _ => Ty::object(),
                };
                self.subtype(&first, sup);
            }
            _ => {}
        }
    }

    /// ‹`inner` <= `outer`›: type argument containment.
    fn contained(&mut self, inner: &TyArg, outer: &TyArg) {
        match (inner, outer) {
            (_, TyArg::Any) => {}
            (TyArg::Type(a), TyArg::Type(b)) => self.equal(a, b),
            (TyArg::Type(a) | TyArg::Extends(a), TyArg::Extends(b)) => self.subtype(a, b),
            (TyArg::Any, TyArg::Extends(b)) => self.subtype(&Ty::object(), b),
            (TyArg::Type(a) | TyArg::Super(a), TyArg::Super(b)) => self.subtype(b, a),
            _ => self.sound = false,
        }
    }

    /// ‹`a` = `b`›.
    fn equal(&mut self, a: &Ty, b: &Ty) {
        if !self.spend() || matches!(a, Ty::Error) || matches!(b, Ty::Error) {
            return;
        }
        if let Some(v) = self.var(a) {
            self.bounds.entry(v).or_default().equal.push(b.clone());
            return;
        }
        if let Some(v) = self.var(b) {
            self.bounds.entry(v).or_default().equal.push(a.clone());
            return;
        }
        match (a, b) {
            (
                Ty::Class {
                    name: x, args: xa, ..
                },
                Ty::Class {
                    name: y, args: ya, ..
                },
            ) if x == y && xa.len() == ya.len() => {
                for (p, q) in xa.iter().zip(ya) {
                    match (p, q) {
                        (TyArg::Type(s), TyArg::Type(t))
                        | (TyArg::Extends(s), TyArg::Extends(t))
                        | (TyArg::Super(s), TyArg::Super(t)) => self.equal(s, t),
                        (TyArg::Any, TyArg::Any) => {}
                        _ => self.sound = false,
                    }
                }
            }
            (Ty::Array(x), Ty::Array(y)) => self.equal(x, y),
            _ if a == b => {}
            _ if proper(a, &self.vars) && proper(b, &self.vars) => self.sound = false,
            _ => {}
        }
    }

    /// Resolves the variables (JLS 18.4): equal bounds first, then the least upper bound of the
    /// lower ones, the upper ones, the declared bound. A resolved variable is put in the bounds
    /// of the others, which are resolved again, until no more resolve.
    fn resolve(&mut self, declared: &HashMap<String, Vec<Ty>>) -> BTreeMap<String, Ty> {
        let mut found: BTreeMap<String, Ty> = BTreeMap::new();
        let order: Vec<String> = self.vars.iter().cloned().collect();
        for _ in 0..=order.len() {
            let mut progress = false;
            for v in &order {
                if found.contains_key(v) {
                    continue;
                }
                let subst: Substitution = found
                    .iter()
                    .map(|(k, t)| (k.clone(), TyArg::Type(t.clone())))
                    .collect();
                let bounds = self.bounds.get(v).cloned().unwrap_or_default();
                let fill = |t: &Ty| self.system.substitute(t, &subst);
                let equal: Vec<Ty> = bounds
                    .equal
                    .iter()
                    .map(fill)
                    .filter(|t| proper(t, &self.vars))
                    .collect();
                let lower: Vec<Ty> = bounds
                    .lower
                    .iter()
                    .map(fill)
                    .filter(|t| proper(t, &self.vars))
                    .collect();
                let upper: Vec<Ty> = bounds
                    .upper
                    .iter()
                    .map(fill)
                    .filter(|t| proper(t, &self.vars))
                    .collect();
                let waiting = bounds.equal.len() + bounds.lower.len() + bounds.upper.len()
                    > equal.len() + lower.len() + upper.len();
                let value = if let Some(first) = equal.first() {
                    if equal.iter().any(|e| e != first) {
                        self.sound = false;
                    }
                    Some(first.clone())
                } else if !lower.is_empty() {
                    Some(self.lub(&lower))
                } else if waiting {
                    None
                } else if !upper.is_empty() {
                    Some(if upper.len() == 1 {
                        upper[0].clone()
                    } else {
                        Ty::Intersection(upper.clone())
                    })
                } else {
                    let bound = declared.get(v).and_then(|b| b.first()).map(fill);
                    Some(
                        bound
                            .filter(|t| proper(t, &self.vars))
                            .unwrap_or_else(Ty::object),
                    )
                };
                if let Some(value) = value {
                    for up in &upper {
                        if !self.system.is_subtype(&value, up)
                            && !self.system.is_assignable(&value, up)
                        {
                            self.sound = false;
                        }
                    }
                    found.insert(v.clone(), value);
                    progress = true;
                }
            }
            if !progress {
                break;
            }
        }
        for v in &order {
            if !found.contains_key(v) {
                // Bounds that only name each other: their declared bounds, erased.
                let bound = declared
                    .get(v)
                    .and_then(|b| b.first())
                    .map(|b| self.system.erasure(b));
                found.insert(v.clone(), bound.unwrap_or_else(Ty::object));
            }
        }
        if !self.sound && self.steps > MAX_STEPS {
            for value in found.values_mut() {
                *value = Ty::Error;
            }
        }
        found
    }

    /// The least upper bound of proper types (JLS 4.10.4), as far as T3 needs: a common type
    /// when one is a supertype of all, else the most specific class all share, parameterized
    /// as the first when they agree and with `?` where they do not.
    fn lub(&self, types: &[Ty]) -> Ty {
        let types: Vec<Ty> = types
            .iter()
            .map(|t| match t {
                Ty::Primitive(p) => Ty::boxed(*p).unwrap_or(Ty::Error),
                other => other.clone(),
            })
            .filter(|t| !matches!(t, Ty::Null))
            .collect();
        let Some(first) = types.first() else {
            return Ty::Null;
        };
        if let Some(top) = types
            .iter()
            .find(|t| types.iter().all(|u| self.system.is_subtype(u, t)))
        {
            return top.clone();
        }
        // The erased supertypes all share, nearest to the first type first.
        let candidates = |t: &Ty| -> Vec<String> {
            let Some(name) = t.class_name() else {
                return vec![Ty::OBJECT.to_string()];
            };
            std::iter::once(name.to_string())
                .chain(self.system.members.ancestors(name))
                .collect()
        };
        let shared: Vec<String> = candidates(first)
            .into_iter()
            .filter(|c| types.iter().all(|t| candidates(t).contains(c)))
            .collect();
        // The minimal ones: no other shared one is their subtype.
        let minimal: Vec<&String> = shared
            .iter()
            .filter(|c| {
                !shared
                    .iter()
                    .any(|d| d != *c && self.system.is_subtype(&Ty::class(d), &Ty::class(c)))
            })
            .collect();
        let parameterized = |class: &str| -> Ty {
            let views: Vec<Ty> = types
                .iter()
                .filter_map(|t| self.system.as_super(t, class))
                .collect();
            match views.first() {
                Some(Ty::Class { name, args, .. }) if !args.is_empty() => {
                    let args = args
                        .iter()
                        .enumerate()
                        .map(|(i, arg)| {
                            let same = views.iter().all(|v| matches!(v, Ty::Class { args: other, .. } if other.get(i) == Some(arg)));
                            if same { arg.clone() } else { TyArg::Any }
                        })
                        .collect();
                    Ty::Class {
                        name: name.clone(),
                        args,
                        outer: None,
                    }
                }
                Some(view) => view.clone(),
                None => Ty::class(class),
            }
        };
        match minimal.as_slice() {
            [] => Ty::object(),
            [one] => parameterized(one),
            several => Ty::Intersection(several.iter().map(|c| parameterized(c)).collect()),
        }
    }
}

impl<C: ClassPath + ?Sized> TypeSystem<'_, C> {
    /// Infers the type arguments of an invocation of `method` of class `owner` with arguments
    /// of types `args` (`Ty::Error` for one not known yet, as an implicitly typed lambda), the
    /// class seen from `receiver` (its type variables standing for the receiver's arguments),
    /// meant to have type `target` when the call is in an assignment or return context.
    pub fn infer(
        &self,
        method: &MethodStub,
        owner: &str,
        receiver: Option<&Ty>,
        args: &[Ty],
        target: Option<&Ty>,
    ) -> Inferred {
        let args: Vec<Arg> = args.iter().cloned().map(Arg::Expr).collect();
        self.infer_poly(method, owner, receiver, &args, target, &mut |_, _| None)
    }

    /// [`Self::infer`] with lambdas and method references among the arguments (JLS 18.5.2):
    /// inference first goes by the other arguments; each lambda or reference then has its
    /// parameter types from the function type of its parameter, and `typed` (its index and
    /// those types) answers the type its body or method returns, which bounds the function
    /// type's return before inference goes on. `typed` answers none for a body returning
    /// nothing or not known.
    pub fn infer_poly(
        &self,
        method: &MethodStub,
        owner: &str,
        receiver: Option<&Ty>,
        args: &[Arg],
        target: Option<&Ty>,
        typed: &mut dyn FnMut(usize, &[Ty]) -> Option<Ty>,
    ) -> Inferred {
        let class_subst = receiver
            .and_then(|r| self.as_super(r, owner))
            .map(|seen| self.substitution_of(&seen))
            .unwrap_or_default();
        let view = |ty: &devforge_java_stubs::TypeRef| {
            self.substitute(&Ty::from_resolved(ty), &class_subst)
        };
        let invocation = Invocation {
            declared: method
                .type_parameters
                .iter()
                .map(|p| (p.name.clone(), p.bounds.iter().map(view).collect()))
                .collect(),
            parameters: method.parameters.iter().map(|p| view(&p.ty)).collect(),
            varargs: method.modifiers.has(Modifiers::VARARGS),
            result: view(&method.return_type),
        };
        self.solve(invocation, args, target, typed)
    }

    /// The type of `new C<>(args)` with constructor `constructor` of class `class` (JLS
    /// 15.9.3): the constructor taken as a method with the class's type parameters and its own,
    /// returning `C` of the class's parameters.
    pub fn infer_diamond(
        &self,
        class: &str,
        constructor: &MethodStub,
        args: &[Ty],
        target: Option<&Ty>,
    ) -> Inferred {
        let class_params = self.type_parameters(class);
        let made = Ty::Class {
            name: class.to_string(),
            args: class_params
                .iter()
                .map(|(name, _)| TyArg::Type(Ty::Variable(name.clone())))
                .collect(),
            outer: None,
        };
        let mut declared = class_params;
        declared.extend(constructor.type_parameters.iter().map(|p| {
            (
                p.name.clone(),
                p.bounds.iter().map(Ty::from_resolved).collect(),
            )
        }));
        let parameters: Vec<Ty> = constructor
            .parameters
            .iter()
            .map(|p| Ty::from_resolved(&p.ty))
            .collect();
        let args: Vec<Arg> = args.iter().cloned().map(Arg::Expr).collect();
        let invocation = Invocation {
            declared,
            parameters,
            varargs: constructor.modifiers.has(Modifiers::VARARGS),
            result: made,
        };
        self.solve(invocation, &args, target, &mut |_, _| None)
    }

    /// Infers the variables of `invocation` from `args` and `target`, lambdas and references
    /// typed through `typed` (see [`Self::infer_poly`]).
    fn solve(
        &self,
        invocation: Invocation,
        args: &[Arg],
        target: Option<&Ty>,
        typed: &mut dyn FnMut(usize, &[Ty]) -> Option<Ty>,
    ) -> Inferred {
        let Invocation {
            declared,
            mut parameters,
            varargs,
            result,
        } = invocation;
        let declared = declared.as_slice();
        let mut inference = Inference {
            system: self,
            vars: declared.iter().map(|(name, _)| name.clone()).collect(),
            bounds: HashMap::new(),
            steps: 0,
            sound: true,
        };
        // Bounds the declaration gives: `T extends B`.
        for (v, bounds) in declared {
            for bound in bounds {
                inference
                    .bounds
                    .entry(v.clone())
                    .or_default()
                    .upper
                    .push(bound.clone());
            }
        }
        let varargs = varargs && !parameters.is_empty();
        let spread = varargs
            && !(args.len() == parameters.len()
                && matches!(args.last(), Some(Arg::Expr(Ty::Array(_)))));
        let parameter_of = |i: usize| -> Option<Ty> {
            let last = parameters.len().saturating_sub(1);
            if spread && i >= last {
                Some(match &parameters[last] {
                    Ty::Array(element) => element.as_ref().clone(),
                    other => other.clone(),
                })
            } else {
                parameters.get(i).cloned()
            }
        };
        // The expressions first.
        for (i, arg) in args.iter().enumerate() {
            if let (Arg::Expr(ty), Some(parameter)) = (arg, parameter_of(i)) {
                inference.compatible(ty, &parameter);
            }
        }
        // Then lambdas and references, their parameter types from what is known so far.
        let declared_map: HashMap<String, Vec<Ty>> = declared.iter().cloned().collect();
        let poly: Vec<usize> = (0..args.len())
            .filter(|&i| !matches!(args[i], Arg::Expr(_)))
            .collect();
        if !poly.is_empty() {
            let tentative = inference.clone().resolve(&declared_map);
            let known: Substitution = tentative
                .iter()
                .map(|(k, t)| (k.clone(), TyArg::Type(t.clone())))
                .collect();
            for i in poly {
                let Some(parameter) = parameter_of(i) else {
                    continue;
                };
                // The function type with the variables in it, and with what is known of them.
                let (Some(open), Some(known_fn)) = (
                    self.function_type(&parameter),
                    self.function_type(&self.substitute(&parameter, &known)),
                ) else {
                    inference.sound = false;
                    continue;
                };
                if let Arg::Lambda { arity, explicit } = &args[i] {
                    if *arity != open.parameters.len() {
                        inference.sound = false;
                        continue;
                    }
                    if let Some(explicit) = explicit {
                        for (written, wanted) in explicit.iter().zip(&open.parameters) {
                            inference.equal(written, wanted);
                        }
                    }
                }
                if let Some(returned) = typed(i, &known_fn.parameters)
                    && !open.return_type.is_void()
                {
                    inference.compatible(&returned, &open.return_type);
                }
            }
        }
        if let Some(target) = target
            && !result.is_void()
            && !matches!(result, Ty::Error)
        {
            inference.compatible(&result, target);
        }
        let type_args = inference.resolve(&declared_map);
        let subst: Substitution = type_args
            .iter()
            .map(|(k, t)| (k.clone(), TyArg::Type(t.clone())))
            .collect();
        for parameter in &mut parameters {
            *parameter = self.substitute(parameter, &subst);
        }
        Inferred {
            return_type: self.substitute(&result, &subst),
            parameters,
            type_args,
            sound: inference.sound,
        }
    }
}

#[cfg(test)]
#[path = "inference_test.rs"]
mod tests;
