//! Capture conversion, `var` and the types of conditional and switch expressions (JLS 5.1.10,
//! 4.10.5, 14.4.1, 15.25, 15.28.1).
//!
//! Capturing a parameterized type replaces each wildcard argument by a fresh type variable
//! between bounds: `?` below the parameter's declared bound, `? extends T` below `T` and that
//! bound, `? super T` above `T`. So `List<? super Integer>.add` takes an `Integer` and
//! `List<? extends Number>.add` takes nothing but `null`. A `var` has its initializer's type
//! projected upward: captured variables become the wildcards they bound again.

use std::sync::atomic::{AtomicU32, Ordering};

use devforge_java_resolve::ClassPath;
use devforge_java_stubs::Primitive;

use crate::generics::Substitution;
use crate::system::TypeSystem;
use crate::ty::{Captured, Ty, TyArg};

/// Ids of captured variables, unique in the process.
static NEXT_CAPTURE: AtomicU32 = AtomicU32::new(1);

impl<C: ClassPath + ?Sized> TypeSystem<'_, C> {
    /// The greatest lower bound of two types: the one below the other, else both.
    pub fn glb(&self, a: &Ty, b: &Ty) -> Ty {
        if self.is_subtype(a, b) {
            a.clone()
        } else if self.is_subtype(b, a) {
            b.clone()
        } else {
            let mut types = Vec::new();
            for t in [a, b] {
                match t {
                    Ty::Intersection(parts) => types.extend(parts.iter().cloned()),
                    other => types.push(other.clone()),
                }
            }
            Ty::Intersection(types)
        }
    }

    /// `ty` captured (JLS 5.1.10): a parameterized class type with each wildcard argument a
    /// fresh captured variable; any other type as it is.
    pub fn capture(&self, ty: &Ty) -> Ty {
        let Ty::Class { name, args, outer } = ty else {
            return ty.clone();
        };
        if !args.iter().any(|a| !matches!(a, TyArg::Type(_))) {
            return ty.clone();
        }
        let params = self.type_parameters(name);
        // The declared bounds see the arguments that are no wildcards; a parameter standing
        // for a wildcard reads as its own bound there.
        let known: Substitution = params
            .iter()
            .zip(args)
            .filter_map(|((p, _), a)| match a {
                TyArg::Type(t) => Some((p.clone(), TyArg::Type(t.clone()))),
                _ => None,
            })
            .collect();
        let captured: Vec<TyArg> = args
            .iter()
            .enumerate()
            .map(|(i, arg)| {
                let declared = params
                    .get(i)
                    .and_then(|(_, bounds)| bounds.first())
                    .map(|b| self.substitute(b, &known))
                    .filter(|b| !matches!(b, Ty::Variable(_)))
                    .unwrap_or_else(Ty::object);
                let (upper, lower) = match arg {
                    TyArg::Type(t) => return TyArg::Type(t.clone()),
                    TyArg::Any => (declared, None),
                    TyArg::Extends(t) => (self.glb(t, &declared), None),
                    TyArg::Super(t) => (declared, Some(t.clone())),
                };
                TyArg::Type(Ty::Captured(Box::new(Captured {
                    id: NEXT_CAPTURE.fetch_add(1, Ordering::Relaxed),
                    upper,
                    lower,
                    wildcard: arg.clone(),
                })))
            })
            .collect();
        Ty::Class {
            name: name.clone(),
            args: captured,
            outer: outer.clone(),
        }
    }

    /// `ty` with its captured variables projected upward (JLS 4.10.5): one standing for a
    /// type becomes its upper bound, one standing as an argument the wildcard it bounds.
    pub fn upward_projection(&self, ty: &Ty) -> Ty {
        match ty {
            Ty::Captured(captured) => self.upward_projection(&captured.upper),
            Ty::Class { name, args, outer } => Ty::Class {
                name: name.clone(),
                args: args.iter().map(|a| self.project_arg(a)).collect(),
                outer: outer.as_ref().map(|o| Box::new(self.upward_projection(o))),
            },
            Ty::Array(element) => Ty::array(self.upward_projection(element)),
            Ty::Intersection(types) => {
                Ty::Intersection(types.iter().map(|t| self.upward_projection(t)).collect())
            }
            other => other.clone(),
        }
    }

    fn project_arg(&self, arg: &TyArg) -> TyArg {
        match arg {
            TyArg::Type(Ty::Captured(captured)) => match (&captured.lower, &captured.upper) {
                (Some(lower), _) => TyArg::Super(self.upward_projection(lower)),
                (None, upper) if upper.class_name() == Some(Ty::OBJECT) => TyArg::Any,
                (None, upper) => TyArg::Extends(self.upward_projection(upper)),
            },
            TyArg::Type(t) => TyArg::Type(self.upward_projection(t)),
            TyArg::Extends(t) => TyArg::Extends(self.upward_projection(t)),
            TyArg::Super(t) => TyArg::Super(self.upward_projection(t)),
            TyArg::Any => TyArg::Any,
        }
    }

    /// The type of `var x = <initializer>` (JLS 14.4.1): the initializer's type projected
    /// upward; none for `null` and `void`, which give no type.
    pub fn var_type(&self, initializer: &Ty) -> Option<Ty> {
        match initializer {
            Ty::Null => None,
            t if t.is_void() => None,
            t => Some(self.upward_projection(t)),
        }
    }

    /// The type of `c ? a : b` (JLS 15.25): boolean when both are; numeric when both are,
    /// the same type or one's unboxed type or the promoted one; `null` and a primitive the box;
    /// otherwise the least upper bound of the boxed types.
    pub fn conditional_type(&self, a: &Ty, b: &Ty) -> Ty {
        self.common_type(&[a.clone(), b.clone()])
    }

    /// The type of a switch expression whose results have types `arms` (JLS 15.28.1), by the
    /// same rules as the conditional operator.
    pub fn common_type(&self, arms: &[Ty]) -> Ty {
        let arms: Vec<&Ty> = arms.iter().filter(|t| !matches!(t, Ty::Error)).collect();
        let Some(first) = arms.first() else {
            return Ty::Error;
        };
        if arms.iter().all(|t| *t == *first) {
            return (*first).clone();
        }
        let unboxed = |t: &Ty| -> Option<Primitive> {
            match t {
                Ty::Primitive(p) => Some(*p),
                other => self.unbox(other),
            }
        };
        if arms.iter().all(|t| unboxed(t) == Some(Primitive::Boolean)) {
            return Ty::Primitive(Primitive::Boolean);
        }
        let numeric: Option<Vec<Primitive>> = arms
            .iter()
            .map(|t| unboxed(t).filter(|p| !matches!(p, Primitive::Boolean | Primitive::Void)))
            .collect();
        if let Some(numeric) = numeric {
            if numeric.iter().all(|p| *p == numeric[0]) {
                return Ty::Primitive(numeric[0]);
            }
            return numeric
                .iter()
                .skip(1)
                .try_fold(Ty::Primitive(numeric[0]), |acc, p| {
                    self.binary_promotion(&acc, &Ty::Primitive(*p))
                        .map(Ty::Primitive)
                })
                .unwrap_or(Ty::Error);
        }
        let boxed: Vec<Ty> = arms
            .iter()
            .map(|t| match t {
                Ty::Primitive(p) => Ty::boxed(*p).unwrap_or(Ty::Error),
                other => (*other).clone(),
            })
            .collect();
        let lub = self.lub(&boxed);
        if matches!(lub, Ty::Null) {
            Ty::Null
        } else {
            lub
        }
    }
}

#[cfg(test)]
#[path = "capture_test.rs"]
mod tests;
