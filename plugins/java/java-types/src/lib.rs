//! Java's type system (JLS chapters 4 and 5).
//!
//! - [`Ty`]: a type as the semantic layers see it: primitive, class with its arguments,
//!   array, type variable, the null type, an intersection, or an error where it is not known.
//!   Made from a resolved [`devforge_java_stubs::TypeRef`].
//! - [`TypeSystem`]: erasure, subtyping and the conversions of assignment over the classes of
//!   a class path, with the bounds of the type variables in scope ([`TypeVars`]). Class types
//!   are compared by their classes, their arguments left to the generics of a later stage.
//! - Generics: substitution, a parameterized type as one of its supertypes, containment of
//!   type arguments and the types of members seen from a parameterized type.
//! - Inference ([`TypeSystem::infer`], [`TypeSystem::infer_diamond`]): the type arguments a
//!   generic method's call or a diamond leaves out, from the arguments and the target type.
//! - Functional interfaces ([`TypeSystem::function_type`]), lambdas in inference
//!   ([`TypeSystem::infer_poly`]) and method references ([`TypeSystem::method_ref`]).
//! - Capture conversion ([`TypeSystem::capture`]), `var` ([`TypeSystem::var_type`]) and the
//!   types of conditional and switch expressions ([`TypeSystem::common_type`]).
//! - [`resolve_overload`]: the method a call invokes among those of its name, by the phases
//!   of strict, loose and variable arity invocation and the most specific method.

mod capture;
mod functional;
mod generics;
mod inference;
mod overload;
mod system;
mod ty;

pub use functional::{FunctionType, MethodRefTarget};
pub use generics::Substitution;
pub use inference::{Arg, Inferred};
pub use overload::{Candidate, Overload, Phase, resolve as resolve_overload};
pub use system::{TypeSystem, TypeVars};
pub use ty::{Captured, Ty, TyArg};
