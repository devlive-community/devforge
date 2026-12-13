//! The JVM plugin's public crate: what the plugins of JVM languages build on. Another plugin
//! reaches the JVM plugin's code through this crate only, so what lies behind it can change
//! without them.
//!
//! - [`classfile`] reads class files: members, the attributes that declare, descriptors and
//!   generic signatures.
//! - [`archive`] reads where classes are kept: JAR files with their multi-release views, JMOD
//!   files, JDK runtime images and `ct.sym`.

pub use devforge_jvm_archive as archive;
pub use devforge_jvm_classfile as classfile;
