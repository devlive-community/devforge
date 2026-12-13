//! Java stubs: what a Java file declares, its bodies left out. Source files and class files
//! give the same model, so a library without sources and the project's own code answer the
//! same questions; stubs are what name resolution, the class and member indexes and goto
//! symbol read. A stub has a compact binary form to keep in indexes and caches.

mod binary;
mod codec;
mod jdk;
mod keys;
mod model;
mod source;

pub use binary::binary_stub;
pub use codec::FORMAT_VERSION;
pub use jdk::{JdkClasses, jdk_bundle, jdk_key};
pub use keys::{ANNOTATIONS, CLASSES, INDEXES, Keys, MEMBERS, QUALIFIED, SUPERTYPES, stub_keys};
pub use model::{
    Annotation, AnnotationValue, ClassRef, ComponentStub, ExportsStub, FieldStub, FileStub,
    ImportStub, MethodStub, Modifiers, ModuleStub, ParameterStub, Primitive, RequiresStub,
    TypeArgument, TypeKind, TypeParameter, TypeRef, TypeStub,
};
pub use source::{source_stub, type_ref};

/// The stub of the Java source `text`; see [`source_stub`].
pub fn parse_stub(text: &str, file_stem: &str) -> FileStub {
    source_stub(&devforge_java_parser::parse(text).syntax(), file_stem)
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
