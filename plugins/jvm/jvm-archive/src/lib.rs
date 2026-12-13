//! Reads where JVM classes are kept, without a JVM: JAR files with the multi-release view of
//! each Java release, JMOD files, JDK runtime images (`lib/modules`) and `lib/ct.sym`, the
//! APIs of earlier releases. Each reads from several threads at once. What does not read
//! gives `jvm.archive.malformed` with a `reason`, never a panic.

mod ctsym;
mod jar;
mod jimage;
mod zipfile;

pub use ctsym::{CtEntry, CtSym};
pub use jar::{Jar, Jmod};
pub use jimage::{JImage, Location};

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
