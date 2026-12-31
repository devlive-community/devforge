//! What the plugins for languages share that use programs of the user's, in the programs they run
//! beside the IDE:
//!
//! - [`chosen`] finds the programs their settings name, for the settings page too;
//! - [`libraries`] tells what a project uses that is not its own;
//! - [`programs`] finds the user's compilers and tools;
//! - [`sdk`] tells the toolchains plugin about the SDKs of a language, and which a project uses;
//! - [`line_adapter`] is the debug adapter of languages whose programs look into themselves;
//! - [`lldb`] stands between the IDE and LLDB's debug adapter, so that a program can be built
//!   first and the adapter told then where it is;
//! - [`tests`] tells the IDE's test tree about tests;
//! - [`wanted`] reads which version of a language a project asks for.
//!
//! It knows no language and no plugin.

pub mod chosen;
pub mod libraries;
pub mod line_adapter;
pub mod lldb;
/// The messages between the IDE and a debug adapter.
pub use devforge_dap_bridge::wire;
pub mod programs;
pub mod sdk;
pub mod tests;
pub mod wanted;
