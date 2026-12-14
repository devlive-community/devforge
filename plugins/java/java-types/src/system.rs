//! Erasure, subtyping and conversions.

use std::collections::HashMap;

use devforge_java_resolve::{ClassPath, Members};
use devforge_java_stubs::Primitive;

use crate::ty::{Ty, TyArg};

/// The type variables in scope, with their bounds (none: `Object`).
#[derive(Debug, Clone, Default)]
pub struct TypeVars {
    bounds: HashMap<String, Vec<Ty>>,
}

impl TypeVars {
    pub fn new() -> Self {
        Self::default()
    }

    /// Declares `name` with `bounds` (shadowing one of the same name).
    pub fn declare(&mut self, name: &str, bounds: Vec<Ty>) {
        self.bounds.insert(name.to_string(), bounds);
    }

    /// The bounds of `name`: `Object` for one declared without, none for one not in scope.
    pub fn bounds(&self, name: &str) -> Option<Vec<Ty>> {
        self.bounds.get(name).map(|bounds| {
            if bounds.is_empty() {
                vec![Ty::object()]
            } else {
                bounds.clone()
            }
        })
    }
}

/// Classes every array type is a subtype of.
const ARRAY_SUPERTYPES: [&str; 3] = [
    "java.lang.Object",
    "java.lang.Cloneable",
    "java.io.Serializable",
];
/// How deep bounds are followed, against cycles in broken code (`T extends U, U extends T`).
const MAX_DEPTH: usize = 16;

/// The type system over the classes of a class path.
#[derive(Debug)]
pub struct TypeSystem<'a, C: ClassPath + ?Sized> {
    pub(crate) classes: &'a C,
    pub(crate) members: Members<'a, C>,
    pub(crate) vars: &'a TypeVars,
}

/// The rank of a primitive type in the widening order: `byte < short < int < long < float <
/// double`, `char < int`.
fn rank(p: Primitive) -> Option<u8> {
    Some(match p {
        Primitive::Byte => 1,
        Primitive::Short | Primitive::Char => 2,
        Primitive::Int => 3,
        Primitive::Long => 4,
        Primitive::Float => 5,
        Primitive::Double => 6,
        Primitive::Boolean | Primitive::Void => return None,
    })
}

/// Whether primitive `from` widens to `to` (JLS 5.1.2), identity included.
pub fn widens(from: Primitive, to: Primitive) -> bool {
    if from == to {
        return true;
    }
    match (rank(from), rank(to)) {
        // `char` widens to int and up, and nothing widens to `char`; `byte` and `short` do
        // not widen to `char`.
        (Some(_), _) if to == Primitive::Char => false,
        (Some(f), Some(t)) if from == Primitive::Char => t >= 3 && f < t,
        (Some(f), Some(t)) => f < t,
        _ => false,
    }
}

impl<'a, C: ClassPath + ?Sized> TypeSystem<'a, C> {
    pub fn new(classes: &'a C, vars: &'a TypeVars) -> Self {
        Self {
            classes,
            members: Members::new(classes),
            vars,
        }
    }

    /// The erasure of `ty` (JLS 4.6): a class without arguments, a type variable as its first
    /// bound's erasure, an intersection as its first type's.
    pub fn erasure(&self, ty: &Ty) -> Ty {
        self.erase(ty, 0)
    }

    fn erase(&self, ty: &Ty, depth: usize) -> Ty {
        match ty {
            Ty::Class { name, .. } => Ty::class(name),
            Ty::Array(element) => Ty::array(self.erase(element, depth)),
            Ty::Variable(name) if depth < MAX_DEPTH => match self.vars.bounds(name) {
                Some(bounds) => bounds
                    .first()
                    .map_or_else(Ty::object, |first| self.erase(first, depth + 1)),
                None => Ty::object(),
            },
            Ty::Variable(_) => Ty::object(),
            Ty::Captured(captured) if depth < MAX_DEPTH => self.erase(&captured.upper, depth + 1),
            Ty::Captured(_) => Ty::object(),
            Ty::Intersection(types) => types
                .first()
                .map_or_else(Ty::object, |first| self.erase(first, depth)),
            other => other.clone(),
        }
    }

    /// Whether `sub` is a subtype of `sup` (JLS 4.10), class types by their classes.
    pub fn is_subtype(&self, sub: &Ty, sup: &Ty) -> bool {
        self.subtype(sub, sup, 0)
    }

    fn subtype(&self, sub: &Ty, sup: &Ty, depth: usize) -> bool {
        if depth > MAX_DEPTH {
            return false;
        }
        if sub == sup || matches!(sub, Ty::Error) || matches!(sup, Ty::Error) {
            return true;
        }
        match (sub, sup) {
            (Ty::Primitive(a), Ty::Primitive(b)) => *a != Primitive::Void && widens(*a, *b),
            (Ty::Null, sup) => sup.is_reference(),
            // A captured wildcard is below its upper bound and above its lower one.
            (Ty::Captured(captured), sup) => self.subtype(&captured.upper, sup, depth + 1),
            (sub, Ty::Captured(captured)) => captured
                .lower
                .as_ref()
                .is_some_and(|lower| self.subtype(sub, lower, depth + 1)),
            // A variable is a subtype of what its bounds are subtypes of.
            (Ty::Variable(name), sup) => {
                if let Ty::Variable(other) = sup
                    && other == name
                {
                    return true;
                }
                self.vars
                    .bounds(name)
                    .unwrap_or_else(|| vec![Ty::object()])
                    .iter()
                    .any(|bound| self.subtype(bound, sup, depth + 1))
            }
            (Ty::Intersection(types), sup) => types.iter().any(|t| self.subtype(t, sup, depth + 1)),
            (sub, Ty::Intersection(types)) => types.iter().all(|t| self.subtype(sub, t, depth + 1)),
            (Ty::Array(a), Ty::Array(b)) => match (a.as_ref(), b.as_ref()) {
                (a, b) if a.is_primitive() || b.is_primitive() => a == b,
                (a, b) => self.subtype(a, b, depth + 1),
            },
            (Ty::Array(_), Ty::Class { name, .. }) => ARRAY_SUPERTYPES.contains(&name.as_str()),
            // A parameterized supertype: the subtype seen as it, each argument contained.
            (Ty::Class { .. }, Ty::Class { name: b, args, .. }) if !args.is_empty() => {
                match self.as_super(sub, b) {
                    Some(Ty::Class { args: found, .. }) => {
                        found.len() == args.len()
                            && args
                                .iter()
                                .zip(&found)
                                .all(|(outer, inner)| self.contains(outer, inner))
                    }
                    _ => false,
                }
            }
            (Ty::Class { name: a, .. }, Ty::Class { name: b, .. }) => {
                a == b || b == Ty::OBJECT || self.members.ancestors(a).iter().any(|c| c == b)
            }
            // `T <: S` for a variable `S` only through `T`'s own bounds, handled above.
            _ => false,
        }
    }

    /// Whether a value of type `from` may be assigned to a variable of type `to` (JLS 5.2):
    /// identity, widening primitive or reference conversion, boxing then widening reference,
    /// unboxing then widening primitive. A constant's narrowing is left to whoever knows the
    /// constant.
    pub fn is_assignable(&self, from: &Ty, to: &Ty) -> bool {
        if self.is_subtype(from, to) {
            return true;
        }
        match (from, to) {
            // Unchecked conversion: a raw type to a parameterization of it or its supertypes.
            (Ty::Class { args: raw, .. }, Ty::Class { name, args, .. })
                if raw.is_empty() && !args.is_empty() =>
            {
                self.is_subtype(from, &Ty::class(name))
            }
            // Boxing, then widening reference: `int` to `Integer`, `Number`, `Object`.
            (Ty::Primitive(p), to) if to.is_reference() => {
                Ty::boxed(*p).is_some_and(|boxed| self.is_subtype(&boxed, to))
            }
            // Unboxing, then widening primitive: `Integer` to `int`, `long`.
            (from, Ty::Primitive(to)) => self.unbox(from).is_some_and(|p| widens(p, *to)),
            _ => false,
        }
    }

    /// The primitive type a value of `ty` unboxes to: a box class, or a variable bounded by
    /// one.
    pub fn unbox(&self, ty: &Ty) -> Option<Primitive> {
        match ty {
            Ty::Class { .. } => ty.unboxed(),
            Ty::Variable(name) => self
                .vars
                .bounds(name)?
                .iter()
                .find_map(|bound| bound.unboxed()),
            _ => None,
        }
    }

    /// The type both operands of a numeric binary operator are promoted to (JLS 5.6): after
    /// unboxing, `double` if either is, else `float`, else `long`, else `int`. None when one
    /// is not numeric.
    pub fn binary_promotion(&self, a: &Ty, b: &Ty) -> Option<Primitive> {
        let numeric = |t: &Ty| -> Option<Primitive> {
            let p = match t {
                Ty::Primitive(p) => *p,
                other => self.unbox(other)?,
            };
            rank(p).map(|_| p)
        };
        let (a, b) = (numeric(a)?, numeric(b)?);
        Some(if a == Primitive::Double || b == Primitive::Double {
            Primitive::Double
        } else if a == Primitive::Float || b == Primitive::Float {
            Primitive::Float
        } else if a == Primitive::Long || b == Primitive::Long {
            Primitive::Long
        } else {
            Primitive::Int
        })
    }

    /// The type a numeric unary operator promotes its operand to (JLS 5.6): `int` for the
    /// smaller ones, itself otherwise.
    pub fn unary_promotion(&self, ty: &Ty) -> Option<Primitive> {
        let p = match ty {
            Ty::Primitive(p) => *p,
            other => self.unbox(other)?,
        };
        Some(match rank(p)? {
            0..=3 => Primitive::Int,
            _ => p,
        })
    }

    /// Whether `ty` is reifiable (JLS 4.7): known whole at run time.
    pub fn is_reifiable(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Primitive(_) | Ty::Null | Ty::Error => true,
            Ty::Class { args, outer, .. } => {
                args.iter().all(|a| matches!(a, TyArg::Any))
                    && outer.as_ref().is_none_or(|o| self.is_reifiable(o))
            }
            Ty::Array(element) => self.is_reifiable(element),
            Ty::Variable(_) | Ty::Intersection(_) | Ty::Captured(_) => false,
        }
    }
}

#[cfg(test)]
#[path = "system_test.rs"]
mod tests;
