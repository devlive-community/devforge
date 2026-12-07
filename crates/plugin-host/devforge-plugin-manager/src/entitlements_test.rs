use std::collections::BTreeSet;

use devforge_base::ParamValue;
use devforge_plugin_manifest::{Edition, Manifest};

use super::{
    CommunityEntitlements, EntitlementProvider, LicenseInfo, check_entitled, edition_feature,
};

pub(crate) struct Licensed {
    pub(crate) edition: Edition,
    pub(crate) features: BTreeSet<String>,
}

impl Licensed {
    pub(crate) fn new(edition: Edition, features: &[&str]) -> Self {
        Self {
            edition,
            features: features.iter().map(ToString::to_string).collect(),
        }
    }
}

impl EntitlementProvider for Licensed {
    fn edition(&self) -> Edition {
        self.edition
    }

    fn is_entitled(&self, feature: &str) -> bool {
        self.features.contains(feature)
            || [Edition::Community, Edition::Ultimate]
                .into_iter()
                .any(|edition| edition <= self.edition && edition_feature(edition) == feature)
    }

    fn license(&self) -> LicenseInfo {
        LicenseInfo {
            edition: self.edition,
            licensee: Some("Example Ltd".into()),
            expires_ms: None,
        }
    }
}

fn manifest(plugin_extra: &str) -> Manifest {
    Manifest::parse(&format!(
        "schema = 1\n[plugin]\nid = \"org.devlive.devforge.profiler\"\nname = \"plugin.profiler.name\"\nversion = \"1.0.0\"\n{plugin_extra}\n[compatibility]\nplatform = \"^1.0\""
    ))
    .expect("manifest")
}

#[test]
fn community_grants_only_community() {
    let community = CommunityEntitlements;
    assert_eq!(community.edition(), Edition::Community);
    assert!(community.is_entitled("edition.community"));
    assert!(!community.is_entitled("edition.ultimate"));
    assert!(!community.is_entitled("vendor:acme:charts"));
    assert_eq!(community.license().licensee, None);
    assert!(check_entitled(&manifest(""), &community).is_ok());
}

#[test]
fn reports_the_missing_edition_and_features() {
    let needs = manifest(
        "edition = \"ultimate\"\nentitlements = [\"profiler.async\", \"vendor:acme:charts\"]",
    );
    let error = check_entitled(&needs, &CommunityEntitlements).expect_err("missing");
    assert_eq!(error.code(), "plugin.entitlement.missing");
    assert_eq!(
        error.param("edition"),
        Some(&ParamValue::Text("edition.ultimate".into()))
    );
    let features = error
        .param("features")
        .map(ToString::to_string)
        .unwrap_or_default();
    assert!(features.contains("profiler.async") && features.contains("vendor:acme:charts"));

    let ultimate = Licensed::new(Edition::Ultimate, &["profiler.async"]);
    let error = check_entitled(&needs, &ultimate).expect_err("one feature missing");
    assert!(error.param("edition").is_none());
    let features = error
        .param("features")
        .map(ToString::to_string)
        .unwrap_or_default();
    assert!(features.contains("vendor:acme:charts") && !features.contains("profiler.async"));

    let full = Licensed::new(Edition::Ultimate, &["profiler.async", "vendor:acme:charts"]);
    assert!(check_entitled(&needs, &full).is_ok());
}

#[test]
fn a_lower_edition_can_grant_a_higher_edition_feature() {
    // A trial grants the Ultimate feature without being the Ultimate edition.
    let trial = Licensed::new(Edition::Community, &["edition.ultimate"]);
    assert!(check_entitled(&manifest("edition = \"ultimate\""), &trial).is_ok());
}
