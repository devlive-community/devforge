//! Generics (JLS 4.5, 4.8, 4.10.2): substituting type arguments for type variables, a
//! parameterized type seen as one of its supertypes, type argument containment and the types
//! of members seen from a parameterized type.
//!
//! A wildcard argument is kept where it stands as an argument (`List<T>` with `T := ? extends
//! N` is `List<? extends N>`); where a variable stands for a whole type, it is the wildcard's
//! upper bound, short of capture conversion (a later stage): `? extends N` is `N`, `?` and
//! `? super N` the variable's bound.

use std::collections::{HashMap, HashSet};

use devforge_java_resolve::ClassPath;

use crate::system::TypeSystem;
use crate::ty::{Ty, TyArg};

/// Type arguments by type variable.
pub type Substitution = HashMap<String, TyArg>;

/// How many supertypes deep a lookup goes, against cycles in broken code.
const MAX_DEPTH: usize = 64;

impl<C: ClassPath + ?Sized> TypeSystem<'_, C> {
    /// The type parameters of class `name`, with their bounds (none known: none).
    pub fn type_parameters(&self, name: &str) -> Vec<(String, Vec<Ty>)> {
        self.classes
            .class(name)
            .map(|info| {
                info.type_parameters
                    .iter()
                    .enumerate()
                    .map(|(i, p)| {
                        let bounds = info
                            .type_parameter_bounds
                            .get(i)
                            .map(|b| b.iter().map(Ty::from_resolved).collect())
                            .unwrap_or_default();
                        (p.clone(), bounds)
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// What the type variables of class type `ty` stand for: its arguments, by its class's
    /// type parameters; none for a raw type or a class without them.
    pub fn substitution_of(&self, ty: &Ty) -> Substitution {
        let Ty::Class { name, args, .. } = ty else {
            return Substitution::new();
        };
        if args.is_empty() {
            return Substitution::new();
        }
        self.type_parameters(name)
            .into_iter()
            .map(|(p, _)| p)
            .zip(args.iter().cloned())
            .collect()
    }

    /// `ty` with the variables of `subst` replaced.
    pub fn substitute(&self, ty: &Ty, subst: &Substitution) -> Ty {
        if subst.is_empty() {
            return ty.clone();
        }
        match ty {
            Ty::Variable(name) => match subst.get(name) {
                Some(TyArg::Type(t)) | Some(TyArg::Extends(t)) => t.clone(),
                Some(TyArg::Any | TyArg::Super(_)) => self
                    .vars
                    .bounds(name)
                    .and_then(|b| b.first().cloned())
                    .unwrap_or_else(Ty::object),
                None => ty.clone(),
            },
            Ty::Class { name, args, outer } => Ty::Class {
                name: name.clone(),
                args: args.iter().map(|a| self.substitute_arg(a, subst)).collect(),
                outer: outer.as_ref().map(|o| Box::new(self.substitute(o, subst))),
            },
            Ty::Array(element) => Ty::array(self.substitute(element, subst)),
            Ty::Intersection(types) => {
                Ty::Intersection(types.iter().map(|t| self.substitute(t, subst)).collect())
            }
            other => other.clone(),
        }
    }

    fn substitute_arg(&self, arg: &TyArg, subst: &Substitution) -> TyArg {
        match arg {
            // A variable as a whole argument takes the argument it stands for, wildcard or not.
            TyArg::Type(Ty::Variable(name)) if subst.contains_key(name) => {
                subst.get(name).cloned().unwrap_or(TyArg::Any)
            }
            TyArg::Type(t) => TyArg::Type(self.substitute(t, subst)),
            TyArg::Extends(t) => TyArg::Extends(self.substitute(t, subst)),
            TyArg::Super(t) => TyArg::Super(self.substitute(t, subst)),
            TyArg::Any => TyArg::Any,
        }
    }

    /// The direct supertypes of class type `ty`, its arguments substituted: raw when `ty` is
    /// raw and its class generic.
    pub fn direct_supertypes(&self, ty: &Ty) -> Vec<Ty> {
        let Ty::Class { name, args, .. } = ty else {
            return Vec::new();
        };
        let Some(info) = self.classes.class(name) else {
            return Vec::new();
        };
        let raw = args.is_empty() && !info.type_parameters.is_empty();
        let subst = self.substitution_of(ty);
        info.superclass
            .iter()
            .chain(&info.interfaces)
            .map(Ty::from_resolved)
            .map(|t| {
                if raw {
                    self.erasure(&t)
                } else {
                    self.substitute(&t, &subst)
                }
            })
            .collect()
    }

    /// Class type `ty` seen as its supertype (or itself) of class `target`: `ArrayList<String>`
    /// as `Collection` is `Collection<String>`; none when it is no subtype of it.
    pub fn as_super(&self, ty: &Ty, target: &str) -> Option<Ty> {
        let mut seen = HashSet::new();
        let mut pending = vec![ty.clone()];
        while let Some(next) = pending.pop() {
            let Ty::Class { name, .. } = &next else {
                continue;
            };
            if name == target {
                return Some(next);
            }
            if seen.len() >= MAX_DEPTH || !seen.insert(name.clone()) {
                continue;
            }
            pending.extend(self.direct_supertypes(&next).into_iter().rev());
        }
        (target == Ty::OBJECT && matches!(ty, Ty::Class { .. })).then(Ty::object)
    }

    /// Whether type argument `outer` contains `inner` (JLS 4.5.1).
    pub fn contains(&self, outer: &TyArg, inner: &TyArg) -> bool {
        match (outer, inner) {
            (TyArg::Any, _) => true,
            (TyArg::Type(a), TyArg::Type(b)) => {
                a == b || matches!(a, Ty::Error) || matches!(b, Ty::Error)
            }
            (TyArg::Extends(bound), TyArg::Type(t) | TyArg::Extends(t)) => {
                self.is_subtype(t, bound)
            }
            (TyArg::Extends(bound), TyArg::Any | TyArg::Super(_)) => {
                matches!(bound, Ty::Class { name, .. } if name == Ty::OBJECT)
            }
            (TyArg::Super(bound), TyArg::Type(t) | TyArg::Super(t)) => self.is_subtype(bound, t),
            _ => false,
        }
    }

    /// The type of a member of class `owner` declared as `declared`, seen from `receiver`: the
    /// owner's type variables replaced by what `receiver`'s parameterization says (erased for a
    /// raw receiver).
    pub fn member_type(&self, receiver: &Ty, owner: &str, declared: &Ty) -> Ty {
        match self.as_super(receiver, owner) {
            Some(seen @ Ty::Class { .. }) => {
                let generic = !self.type_parameters(owner).is_empty();
                match &seen {
                    Ty::Class { args, .. } if args.is_empty() && generic => self.erasure(declared),
                    _ => self.substitute(declared, &self.substitution_of(&seen)),
                }
            }
            _ => declared.clone(),
        }
    }
}

#[cfg(test)]
#[path = "generics_test.rs"]
mod tests;
