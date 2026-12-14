//! Java name resolution (JLS chapter 6): what the names of a file stand for.
//!
//! - [`ClassPath`]: the classes and packages a file sees (its project's sources, its
//!   libraries and its JDK), by binary name (`java.util.Map$Entry`); [`ClassSet`] keeps them
//!   in memory, made from stubs.
//! - [`FileScope`]: a file's imports resolved, and the type a name written in the file stands
//!   for, from where it is written: type parameters, the enclosing types and their member
//!   types, the single-type imports and the file's own types, its package, the on-demand
//!   imports with `java.lang`. A qualified name is a type's member types after it, or a
//!   package and the types in it. Member types are looked for in the supertypes too.
//! - [`BodyNames`]: the local variables, parameters and pattern variables the names of a body
//!   stand for, with flow-sensitive scopes for pattern variables, and its labels and local
//!   classes.
//! - [`ModuleGraph`] and [`Access`]: which modules read which, which packages a module sees,
//!   and whether code in a class may use a type or a member.
//! - [`Members`]: what a class has with what it inherits: supertypes, member types, the field
//!   a name stands for, the methods of a name that no nearer one overrides.

mod access;
mod captures;
mod class_files;
mod class_path;
mod locals;
mod members;
mod scope;

pub use access::{Access, ModuleGraph, package_of, top_level_of};
pub use captures::{
    Captures, binding_name, class_body, first_ident, is_body_owner, node_at, supertypes,
};
pub use class_files::{add_jar, add_jdk};
pub use class_path::{ClassInfo, ClassPath, ClassSet};
pub use locals::{BodyNames, ClassAt, NameRef};
pub use members::{FieldLookup, Member, Members, OBJECT, erased_parameters};
pub use scope::{FileScope, ImportResolution, Resolution, Resolved};
