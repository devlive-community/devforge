use serde_json::json;

use super::{notice, notice_id, notice_kind};
use crate::model::ToolchainKind;
use crate::project::{Offer, ProjectRequirement};

fn requirement(json: serde_json::Value) -> ProjectRequirement {
    serde_json::from_value(json).expect("requirement")
}

#[test]
fn a_missing_jdk_notice_offers_its_download_and_the_settings_page() {
    let jdk = ToolchainKind::new("jdk").expect("kind");
    let wanted = requirement(json!({
        "kind": "jdk", "version": "21", "recommended": "21",
        "source": { "file": ".java-version", "detail": "21" },
    }));
    let offer = Offer {
        provider: json!({ "plugin": "org.example.jvm", "id": "jdk" }),
        package: "t21".into(),
        name: "Eclipse Temurin 21.0.9".into(),
        size: Some(1),
    };
    let shown = notice(&jdk, "JDK", &wanted, Some(&offer));
    assert_eq!(
        shown,
        json!({
            "id": "missing-jdk",
            "tone": "warning",
            "message": "notice.missing",
            "params": {
                "product": "JDK", "version": "21", "file": ".java-version",
                "name": "Eclipse Temurin 21.0.9",
            },
            "actions": [
                { "id": "download", "label": "notice.download", "primary": true },
                { "id": "choose", "label": "notice.choose", "settings": "toolchains" },
            ],
        })
    );

    let at_least =
        requirement(json!({ "kind": "jdk", "version": ">=17", "source": { "file": "pom.xml" } }));
    let shown = notice(&jdk, "JDK", &at_least, None);
    assert_eq!(shown["message"], "notice.missing-at-least");
    assert_eq!(shown["params"]["version"], "17");
    assert_eq!(
        shown["actions"].as_array().map(Vec::len),
        Some(1),
        "no download to offer"
    );

    let any = requirement(
        json!({ "kind": "gradle", "version": "*", "source": { "file": "build.gradle" } }),
    );
    let gradle = ToolchainKind::new("gradle").expect("kind");
    let shown = notice(&gradle, "Gradle", &any, None);
    assert_eq!(shown["message"], "notice.missing-any");
    assert_eq!(shown["params"]["file"], "build.gradle");
}

#[test]
fn notice_ids_name_their_kind() {
    let maven = ToolchainKind::new("maven").expect("kind");
    assert_eq!(notice_id(&maven), "missing-maven");
    assert_eq!(notice_kind("missing-maven").expect("kind"), maven);
    assert!(notice_kind("other").is_err());
}
