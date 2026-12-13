//! Java stubs: what a Java file declares, its bodies left out. Source files and class files
//! give the same model, so a library without sources and the project's own code answer the
//! same questions; stubs are what name resolution, the class and member indexes and goto
//! symbol read. A stub has a compact binary form to keep in indexes and caches.

mod codec;
mod model;

pub use codec::FORMAT_VERSION;
pub use model::{
    Annotation, AnnotationValue, ClassRef, ComponentStub, ExportsStub, FieldStub, FileStub,
    ImportStub, MethodStub, Modifiers, ModuleStub, ParameterStub, Primitive, RequiresStub,
    TypeArgument, TypeKind, TypeParameter, TypeRef, TypeStub,
};

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
