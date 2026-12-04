//! Plugin dependency resolution.
//!
//! Given the plugin versions that could be installed, the platform and API versions of the
//! running IDE and what the user asked for, the resolver picks exactly one version per needed
//! plugin so that every required dependency is satisfied, no incompatibility is violated and
//! every chosen version runs on this platform. The result is an installation order with
//! dependencies first. Plugin graphs are small, so a backtracking search that prefers the
//! installed version, then the newest, is both fast and predictable.

mod explain;
mod resolve;

pub use explain::{Conflict, Suggestion};
pub use resolve::{
    Candidate, Environment, Rejection, Request, Requirement, RequirementSource, Resolution,
    ResolveError, Universe, resolve,
};
