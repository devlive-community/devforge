//! Extension points: the only way plugins contribute behaviour to the platform and to each
//! other.
//!
//! A plugin *declares* an extension point (`<plugin id>.<name>`); any plugin may *register*
//! extensions to it, either as declarative data from its manifest or as a live instance.
//! Readers take an immutable, already-ordered snapshot (`Arc<[Extension]>`) and never block
//! writers for longer than an `Arc` clone; a write publishes a new snapshot (read-copy-update).

mod bus;
mod order;
mod registry;
mod scope;
mod services;

pub use bus::{MessageBus, PublishReport, Topic};
pub use order::{Order, resolve as resolve_order};
pub use registry::{
    Extension, ExtensionPointDescriptor, ExtensionRegistry, ExtensionValue, RegistryChange,
};
pub use scope::{DisposeReport, Scope};
pub use services::{ServiceContainer, ServiceDescriptor};
