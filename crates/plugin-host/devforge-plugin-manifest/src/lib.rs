//! The plugin manifest (`plugin.toml`).
//!
//! A manifest says who a plugin is, what it runs on, what it needs and what it contributes.
//! Everything declarative in it (extensions, actions, settings, views) takes effect without
//! running plugin code, so the IDE can show and lazily activate plugins cheaply.

mod capability;
mod model;
mod parse;
mod validate;

pub use capability::{
    Access, Capabilities, FsGrant, FsScope, HostGrant, ProcessGrant, UI_PERMISSIONS,
    WORKSPACE_PERMISSIONS, setting_hosts, url_host,
};
pub use model::{
    ANY_PLATFORM, ActionDecl, Activation, Compatibility, DynamicMode, Edition, ExtensionPointDecl,
    LanguagePackDecl, LanguagePackTarget, Level, Manifest, PackDecl, PackMember, Permissions,
    PluginInfo, PluginKind, ResourceDecl, ResourceKind, Runtime, ServiceDecl, SettingsDecl, Vendor,
};
pub use parse::SCHEMA_VERSION;
pub use validate::{
    ActivationEvent, Diagnostic, Severity, archive_format, validate, validate_files,
};
