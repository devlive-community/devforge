//! Functional interfaces, lambdas and method references (JLS 9.8, 9.9, 15.13, 15.27).
//!
//! A functional interface has one abstract method besides those of `Object`; its function
//! type is that method seen from the interface's parameterization, wildcards first replaced by
//! the types they bound (JLS 9.9: `? extends T` and `? super T` are `T`, `?` the variable's
//! bound). A lambda takes its parameter types from the function type of its target; a method
//! reference is the method that a call with the function type's parameters would invoke (on
//! the first one for a reference of a type's instance method), or the constructor for `::new`.

use std::collections::HashSet;

use devforge_java_resolve::{ClassPath, OBJECT, erased_parameters};
use devforge_java_stubs::{MethodStub, Modifiers, TypeKind};

use crate::overload::{Candidate, Overload, resolve as resolve_overload};
use crate::system::TypeSystem;
use crate::ty::{Ty, TyArg};

/// The function type of a functional interface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FunctionType {
    /// The interface declaring the abstract method.
    pub owner: String,
    pub method: String,
    pub parameters: Vec<Ty>,
    pub return_type: Ty,
    pub throws: Vec<Ty>,
}

/// What a method reference stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MethodRefTarget {
    /// The class declaring the method or constructor.
    pub owner: String,
    pub method: MethodStub,
    /// The type a call through the reference has: the method's return type seen from the
    /// receiver, the class made for `::new`.
    pub return_type: Ty,
    /// A reference of a type's instance method whose receiver is the first parameter.
    pub unbound: bool,
}

impl<C: ClassPath + ?Sized> TypeSystem<'_, C> {
    /// `ty` without wildcards, as a function type reads it (JLS 9.9).
    fn non_wildcard(&self, ty: &Ty) -> Ty {
        let Ty::Class { name, args, outer } = ty else {
            return ty.clone();
        };
        let params = self.type_parameters(name);
        Ty::Class {
            name: name.clone(),
            args: args
                .iter()
                .enumerate()
                .map(|(i, arg)| match arg {
                    TyArg::Extends(t) | TyArg::Super(t) => TyArg::Type(t.clone()),
                    TyArg::Any => TyArg::Type(
                        params
                            .get(i)
                            .and_then(|(_, bounds)| bounds.first().cloned())
                            .filter(|b| !matches!(b, Ty::Variable(_)))
                            .unwrap_or_else(Ty::object),
                    ),
                    other => other.clone(),
                })
                .collect(),
            outer: outer.clone(),
        }
    }

    /// The function type of `ty` when it is a functional interface.
    pub fn function_type(&self, ty: &Ty) -> Option<FunctionType> {
        let Ty::Class { name, .. } = ty else {
            return None;
        };
        let info = self.classes.class(name)?;
        if info.kind != TypeKind::Interface {
            return None;
        }
        let object: HashSet<(String, Vec<String>)> = self
            .classes
            .class(OBJECT)
            .map(|o| {
                o.methods
                    .iter()
                    .filter(|m| m.modifiers.has(Modifiers::PUBLIC))
                    .map(|m| (m.name.clone(), erased_parameters(m)))
                    .collect()
            })
            .unwrap_or_default();
        // The abstract methods it has, by signature, the nearest first.
        let mut seen: HashSet<(String, Vec<String>)> = HashSet::new();
        let mut found: Option<(String, MethodStub)> = None;
        let seen_as = self.non_wildcard(ty);
        for class in std::iter::once(name.clone()).chain(self.members.ancestors(name)) {
            if class == OBJECT {
                continue;
            }
            let Some(info) = self.classes.class(&class) else {
                continue;
            };
            // Signatures as the interface sees them: `Base<T>.take(T)` is `take(String)` from
            // an interface extending `Base<String>`, overridden by its `take(String)`.
            let view = self
                .as_super(&seen_as, &class)
                .map(|v| self.substitution_of(&v))
                .unwrap_or_default();
            for method in &info.methods {
                let parameters: Vec<String> = method
                    .parameters
                    .iter()
                    .map(|p| {
                        self.erasure(&self.substitute(&Ty::from_resolved(&p.ty), &view))
                            .to_string()
                    })
                    .collect();
                let key = (method.name.clone(), parameters);
                if method.modifiers.has(Modifiers::STATIC)
                    || method.modifiers.has(Modifiers::PRIVATE)
                    || !seen.insert(key.clone())
                {
                    continue;
                }
                // A default method, or one `Object` has, is not abstract here.
                let abstract_ = !method.modifiers.has(Modifiers::DEFAULT) && !object.contains(&key);
                if abstract_ {
                    match &found {
                        None => found = Some((class.clone(), method.clone())),
                        // Another abstract method: no functional interface (override-equivalent
                        // ones were skipped by signature above).
                        Some(_) => return None,
                    }
                }
            }
        }
        let (owner, method) = found?;
        let view = |declared: &Ty| self.member_type(&seen_as, &owner, declared);
        Some(FunctionType {
            parameters: method
                .parameters
                .iter()
                .map(|p| view(&Ty::from_resolved(&p.ty)))
                .collect(),
            return_type: view(&Ty::from_resolved(&method.return_type)),
            throws: method
                .throws
                .iter()
                .map(|t| view(&Ty::from_resolved(t)))
                .collect(),
            method: method.name.clone(),
            owner,
        })
    }

    /// The method a reference `class::name` (`new` for a constructor) stands for against the
    /// function type's `parameters`; `receiver` is the type of the expression of `expr::name`,
    /// none for a reference through a type.
    pub fn method_ref(
        &self,
        class: &str,
        name: &str,
        receiver: Option<&Ty>,
        parameters: &[Ty],
    ) -> Option<MethodRefTarget> {
        if name == "new" {
            let constructors: Vec<MethodStub> = self.members.constructors(class);
            let candidates = candidates(class, constructors);
            let Overload::Chosen(index, _) =
                resolve_overload(self.classes, &candidates, parameters)
            else {
                return None;
            };
            let method = candidates[index].method.clone();
            let generic = !self.type_parameters(class).is_empty();
            let made = if generic {
                self.infer_diamond(class, &method, parameters, None)
                    .return_type
            } else {
                Ty::class(class)
            };
            return Some(MethodRefTarget {
                owner: class.to_string(),
                method,
                return_type: made,
                unbound: false,
            });
        }
        let all = self.members.methods(class, name);
        let through_type = receiver.is_none();
        let class_ty = Ty::class(class);
        // A static method with all the parameters, or (through an expression) an instance one.
        let first: Vec<(String, MethodStub)> = all
            .iter()
            .filter(|(_, m)| !through_type || m.modifiers.has(Modifiers::STATIC))
            .cloned()
            .collect();
        let pick = |list: &[(String, MethodStub)], args: &[Ty]| -> Option<(String, MethodStub)> {
            let candidates: Vec<Candidate> = list
                .iter()
                .map(|(owner, method)| Candidate {
                    owner: owner.clone(),
                    method: method.clone(),
                    class_bounds: Vec::new(),
                })
                .collect();
            match resolve_overload(self.classes, &candidates, args) {
                Overload::Chosen(i, _) => {
                    Some((candidates[i].owner.clone(), candidates[i].method.clone()))
                }
                _ => None,
            }
        };
        let (found, unbound) = match pick(&first, parameters) {
            Some(found) => (found, false),
            None if through_type && !parameters.is_empty() => {
                // A type's instance method, the first parameter its receiver.
                let instance: Vec<(String, MethodStub)> = all
                    .iter()
                    .filter(|(_, m)| !m.modifiers.has(Modifiers::STATIC))
                    .cloned()
                    .collect();
                (pick(&instance, &parameters[1..])?, true)
            }
            None => return None,
        };
        let (owner, method) = found;
        let seen_from = if unbound {
            parameters.first().cloned()
        } else {
            receiver.cloned().or(Some(class_ty))
        };
        let args: &[Ty] = if unbound {
            &parameters[1..]
        } else {
            parameters
        };
        let return_type = self
            .infer(&method, &owner, seen_from.as_ref(), args, None)
            .return_type;
        Some(MethodRefTarget {
            owner,
            method,
            return_type,
            unbound,
        })
    }
}

fn candidates(owner: &str, methods: Vec<MethodStub>) -> Vec<Candidate> {
    methods
        .into_iter()
        .map(|method| Candidate {
            owner: owner.to_string(),
            method,
            class_bounds: Vec::new(),
        })
        .collect()
}

#[cfg(test)]
#[path = "functional_test.rs"]
mod tests;
