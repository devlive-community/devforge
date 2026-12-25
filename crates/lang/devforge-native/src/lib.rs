//! What the plugins for languages that are compiled to machine code share, in the programs they
//! run beside the IDE:
//!
//! - [`programs`] finds the user's compilers and tools;
//! - [`lldb`] stands between the IDE and LLDB's debug adapter, so that a program can be built
//!   first and the adapter told then where it is;
//! - [`tests`] tells the IDE's test tree about tests.
//!
//! It knows no language and no plugin.

pub mod lldb;
pub mod programs;
pub mod tests;
