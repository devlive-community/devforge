//! Java's type system (JLS chapters 4 and 5).
//!
//! - [`Ty`]: a type as the semantic layers see it: primitive, class with its arguments,
//!   array, type variable, the null type, an intersection, or an error where it is not known.
//!   Made from a resolved [`devforge_java_stubs::TypeRef`].
//! - [`TypeSystem`]: erasure, subtyping and the conversions of assignment over the classes of
//!   a class path, with the bounds of the type variables in scope ([`TypeVars`]). Class types
//!   are compared by their classes, their arguments left to the generics of a later stage.

mod system;
mod ty;

pub use system::{TypeSystem, TypeVars};
pub use ty::{Ty, TyArg};
