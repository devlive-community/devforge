//! A client for debug adapters (the Debug Adapter Protocol): the IDE's way to debug programs
//! of languages whose debugger it does not implement itself.
//!
//! - [`DebugAdapter`] starts an adapter (or reaches one that listens on a port) and talks to
//!   it;
//! - [`Session`] drives one debug session through it: the start handshake, breakpoints,
//!   threads, stepping, stack frames, variables and evaluation, keeping what the program's
//!   state is.
//!
//! It knows no language and no plugin: which adapter debugs what is the IDE's business. Lines
//! and columns are 1-based throughout, as the IDE tells adapters.

pub mod client;
pub mod session;
pub mod wire;

pub use client::{AdapterCommand, AdapterEvents, AdapterOptions, Connection, DebugAdapter};
pub use session::{
    Breakpoint, BreakpointState, Frame, Request, Scope, Session, SessionEvent, SessionListener,
    SessionOptions, State, Step, Stopped, Thread, Variable, Watch, WatchAccess,
};

#[cfg(test)]
mod fixture;
