//! Reads JVM class files (JVMS chapter 4): the constant pool, the class and its members, the
//! attributes that tell what they declare (signatures, annotations, inner classes, records,
//! permitted subclasses, modules...), and the types of descriptors and generic signatures.
//! Bytecode is read on its own, for showing it ([`read_code`]). A file that does not read gives `classfile.malformed` with a `reason`,
//! never a panic: class files come from any JAR.

mod class;
mod code;
mod constant;
mod mutf8;
mod reader;
mod types;

pub use class::{
    Access, Annotation, Attributes, ClassFile, ElementValue, EnclosingMethod, Exports, InnerClass,
    Member, Module, Parameter, RecordComponent, Requires,
};
pub use code::{
    ClassCode, Code, Handler, Instruction, LocalVariable, Operand, disassemble, mnemonic, read_code,
};
pub use constant::{Constant, ConstantPool, ConstantValue};
pub use types::{
    BaseType, ClassSegment, ClassSignature, ClassType, JavaType, MethodDescriptor, MethodSignature,
    TypeArgument, TypeParameter, class_signature, field_descriptor, field_signature,
    method_descriptor, method_signature,
};

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
