//! The project model shared by build-tool importers and language plugins.
//!
//! Importers (Maven, Gradle, manual configuration) describe what a project consists of;
//! language support reads it to know which files are sources, what they depend on and which
//! SDK they compile against. The model knows nothing about any particular build tool or
//! language: kinds and properties are plain strings and JSON values owned by plugins.

mod builder;
mod cache;
mod model;

pub use builder::{ProjectBuilder, ProjectDiff};
pub use cache::WorkspaceCache;
pub use model::{
    ContentRoot, Dependency, DependencyScope, DependencyTarget, EntitySource, Library, Module,
    Project, SdkRef, SourceRoot, SourceRootKind,
};
