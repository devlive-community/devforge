//! Capability routing: which provider answers each capability of a language when several can,
//! such as the IDE's own Java support and a language server for the same files.
//!
//! Providers are named `<plugin>/<id>` (a language server is its plugin and its id). For one
//! language and capability (see [`CAPABILITIES`]) they are asked in order, and a provider that
//! fails or finds nothing hands over to the next; problems (`diagnostics`) are shown from the
//! first provider only. The order is:
//!
//! 1. the one the user chose in the setting [`ROUTES`] (`{<language>: {<capability>:
//!    <provider> | "off" | "auto"}}`), then the others; `off` turns the capability off;
//! 2. otherwise the order plugins declare through [`CAPABILITY_ROUTE_POINT`]:
//!
//!    ```toml
//!    [[extensions."org.devlive.devforge.platform.capabilityRoute"]]
//!    language = "sample"
//!    capability = "completion"
//!    providers = ["com.example.sample/native", "com.example.sample/server"]
//!    ```
//!
//!    providers listed nowhere coming last, in the order they were declared.
//!
//! With the setting [`SHADOW`] on, the next provider is asked too, in the background, and both
//! answers are kept in the shadow log, which `cargo xtask shadow-report` sums up.

use std::sync::RwLock;

use devforge_base::{Error, PluginId, Result};
use devforge_plugin_manifest::Manifest;
use serde::Deserialize;
use serde_json::Value;

/// The platform's extension point for default routes.
pub const CAPABILITY_ROUTE_POINT: &str = "org.devlive.devforge.platform.capabilityRoute";
/// The user's choices.
pub const ROUTES: &str = "languages.routes";
/// Whether the next provider is asked too and both answers kept.
pub const SHADOW: &str = "languages.shadow";
/// The capabilities routed.
pub const CAPABILITIES: [&str; 19] = [
    "completion",
    "hover",
    "definition",
    "implementation",
    "typeDefinition",
    "references",
    "typeHierarchy",
    "callHierarchy",
    "signatureHelp",
    "inlayHints",
    "rename",
    "move",
    "extract",
    "inline",
    "changeSignature",
    "safeDelete",
    "moveMembers",
    "quickFix",
    "diagnostics",
];
/// The choice that turns a capability off.
pub const OFF: &str = "off";
/// The choice that leaves the order to the plugins.
pub const AUTO: &str = "auto";

/// One default route, as a plugin declares it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteDef {
    pub plugin: PluginId,
    pub language: String,
    pub capability: String,
    pub providers: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RoutePayload {
    language: String,
    capability: String,
    providers: Vec<String>,
}

/// A route extension of `manifest`'s plugin.
pub fn route_def(manifest: &Manifest, payload: &Value) -> Result<RouteDef> {
    let plugin = manifest.id();
    let invalid = |reason: String| {
        Error::new("plugin.contribution.invalid")
            .with("plugin", plugin.as_str())
            .with("contribution", CAPABILITY_ROUTE_POINT)
            .with("reason", reason)
    };
    let parsed: RoutePayload =
        serde_json::from_value(payload.clone()).map_err(|e| invalid(e.to_string()))?;
    if parsed.language.is_empty() {
        return Err(invalid("language must not be empty".into()));
    }
    if !CAPABILITIES.contains(&parsed.capability.as_str()) {
        return Err(invalid(format!("unknown capability {}", parsed.capability)));
    }
    if parsed.providers.is_empty() || parsed.providers.iter().any(|p| !p.contains('/')) {
        return Err(invalid("providers are named <plugin>/<id>".into()));
    }
    Ok(RouteDef {
        plugin: plugin.clone(),
        language: parsed.language,
        capability: parsed.capability,
        providers: parsed.providers,
    })
}

/// The routes plugins declare.
#[derive(Debug, Default)]
pub struct Routes {
    defs: RwLock<Vec<RouteDef>>,
}

impl Routes {
    pub fn add(&self, def: RouteDef) {
        self.defs
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .push(def);
    }

    pub fn remove_plugin(&self, plugin: &PluginId) {
        self.defs
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .retain(|d| &d.plugin != plugin);
    }

    /// The declared order for `language` and `capability`: every plugin's list, in the order
    /// the plugins came, each provider once.
    pub fn defaults(&self, language: &str, capability: &str) -> Vec<String> {
        let mut order: Vec<String> = Vec::new();
        let defs = self.defs.read().unwrap_or_else(|p| p.into_inner());
        for def in defs
            .iter()
            .filter(|d| d.language == language && d.capability == capability)
        {
            for provider in &def.providers {
                if !order.contains(provider) {
                    order.push(provider.clone());
                }
            }
        }
        order
    }
}

/// The user's choice for `language` and `capability` in the setting [`ROUTES`]; `None` for
/// [`AUTO`] or nothing.
pub fn choice(routes: Option<&Value>, language: &str, capability: &str) -> Option<String> {
    routes?
        .get(language)?
        .get(capability)?
        .as_str()
        .filter(|choice| !choice.is_empty() && *choice != AUTO)
        .map(str::to_string)
}

/// `candidates` (each with its provider name) in the order they are asked.
pub fn order<T>(
    mut candidates: Vec<(String, T)>,
    defaults: &[String],
    choice: Option<&str>,
) -> Vec<(String, T)> {
    if choice == Some(OFF) {
        return Vec::new();
    }
    let rank = |provider: &str| {
        if choice == Some(provider) {
            0
        } else {
            defaults
                .iter()
                .position(|p| p == provider)
                .map_or(usize::MAX, |at| at + 1)
        }
    };
    // Stable: those of equal rank keep the order they came in.
    candidates.sort_by_key(|(provider, _)| rank(provider));
    candidates
}

#[cfg(test)]
#[path = "capability_routes_test.rs"]
mod tests;
