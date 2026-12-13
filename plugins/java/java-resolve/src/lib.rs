//! Java name resolution (JLS chapter 6): what the names of a file stand for.
//!
//! - [`ClassPath`]: the classes and packages a file sees (its project's sources, its
//!   libraries and its JDK), by binary name (`java.util.Map$Entry`); [`ClassSet`] keeps them
//!   in memory, made from stubs.
//! - [`FileScope`]: a file's imports resolved, and the type a name written in the file stands
//!   for, from where it is written: type parameters, the enclosing types and their member
//!   types, the single-type imports and the file's own types, its package, the on-demand
//!   imports with `java.lang`. A qualified name is a type's member types after it, or a
//!   package and the types in it.

mod class_path;
mod scope;

pub use class_path::{ClassPath, ClassSet};
pub use scope::{FileScope, ImportResolution, Resolution, Resolved};
