//! Entitlements: which editions and features the active license grants.
//!
//! A plugin declares what it needs with `edition` and `entitlements` in its manifest. The
//! open-source build ships [`CommunityEntitlements`], which grants the Community edition only;
//! distributions register their own [`EntitlementProvider`]. A plugin whose needs are not met
//! does not resolve (its dependents neither) and never activates. When the license changes
//! the provider publishes [`ENTITLEMENTS_CHANGED`] and the plugin manager applies it: plugins
//! that lost their entitlements are unloaded, newly entitled ones become available. User data,
//! projects and settings are left alone.

use devforge_base::{Error, Result};
use devforge_ext::Topic;
use devforge_plugin_manifest::{Edition, Manifest};
use serde::{Deserialize, Serialize};

/// The feature name an edition grants, e.g. `edition.ultimate`.
pub fn edition_feature(edition: Edition) -> &'static str {
    match edition {
        Edition::Community => "edition.community",
        Edition::Ultimate => "edition.ultimate",
    }
}

/// What the license says, for display.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LicenseInfo {
    pub edition: Edition,
    pub licensee: Option<String>,
    /// Unix milliseconds.
    pub expires_ms: Option<u64>,
}

/// Answers what the current license allows. Calls must be cheap: they happen on every
/// resolution.
pub trait EntitlementProvider: Send + Sync {
    fn edition(&self) -> Edition;
    /// Whether `feature` is granted. Editions grant `edition.<name>` of themselves and of
    /// every lower edition.
    fn is_entitled(&self, feature: &str) -> bool;
    fn license(&self) -> LicenseInfo;
}

/// The provider of the open-source build: the Community edition and nothing else.
#[derive(Debug, Clone, Copy, Default)]
pub struct CommunityEntitlements;

impl EntitlementProvider for CommunityEntitlements {
    fn edition(&self) -> Edition {
        Edition::Community
    }

    fn is_entitled(&self, feature: &str) -> bool {
        feature == edition_feature(Edition::Community)
    }

    fn license(&self) -> LicenseInfo {
        LicenseInfo {
            edition: Edition::Community,
            licensee: None,
            expires_ms: None,
        }
    }
}

/// Published by a provider when what it grants changed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntitlementsChanged {}

pub const ENTITLEMENTS_CHANGED: Topic<EntitlementsChanged> =
    Topic::new("platform.entitlementsChanged");

/// `plugin.entitlement.missing` when `provider` does not grant everything `manifest` needs:
/// its edition (`edition` parameter) and the features it lists (`features`, a list).
pub fn check_entitled(manifest: &Manifest, provider: &dyn EntitlementProvider) -> Result<()> {
    let edition = manifest.plugin.edition;
    let edition_missing =
        provider.edition() < edition && !provider.is_entitled(edition_feature(edition));
    let features: Vec<String> = manifest
        .plugin
        .entitlements
        .iter()
        .filter(|feature| !provider.is_entitled(feature))
        .cloned()
        .collect();
    if !edition_missing && features.is_empty() {
        return Ok(());
    }
    let mut error = Error::new("plugin.entitlement.missing").with("plugin", manifest.id().as_str());
    if edition_missing {
        error = error.with("edition", edition_feature(edition));
    }
    if !features.is_empty() {
        error = error.with("features", features);
    }
    Err(error)
}

#[cfg(test)]
#[path = "entitlements_test.rs"]
pub(crate) mod tests;
