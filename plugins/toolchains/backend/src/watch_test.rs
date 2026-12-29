use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::json;

use devforge_store::Store;

use super::{Watch, notice, notice_id, notice_kind};
use crate::model::{Arch, Toolchain, ToolchainKind, ToolchainSource, Version};
use crate::project::{Offer, ProjectRequirement};
use crate::registry::Registry;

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
                { "id": "choose", "label": "notice.choose", "settings": "toolchains#jdk" },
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
}

#[test]
fn notice_ids_name_their_kind() {
    let maven = ToolchainKind::new("maven").expect("kind");
    assert_eq!(notice_id(&maven), "missing-maven");
    assert_eq!(notice_kind("missing-maven").expect("kind"), maven);
    assert!(notice_kind("other").is_err());
}

#[test]
fn only_those_told_something_else_before_hear_of_a_change() {
    let dir = tempfile::tempdir().expect("dir");
    let registry = Registry::new(Store::in_memory().expect("store")).expect("registry");
    let kind = ToolchainKind::new("go").expect("kind");
    let add = |version: &str| {
        let home = dir.path().join(version);
        std::fs::create_dir_all(&home).expect("home");
        let version = Version::parse(version).expect("version");
        let source = ToolchainSource::Manual;
        let toolchain = Toolchain::new(kind.clone(), None, version, Arch::X64, home, source);
        registry.add(toolchain).expect("add").id
    };
    let (old, new) = (add("1.21"), add("1.22"));
    let watch = Watch::default();
    watch.asked(&registry, "org.example.go", "/p", &kind);
    assert!(watch.outdated(&registry).is_empty());

    registry
        .choose("/p", &kind, Some(&old), None)
        .expect("choose");
    let told = [("org.example.go".to_string(), "/p".to_string(), kind.clone())];
    assert_eq!(watch.outdated(&registry), told);
    assert!(watch.outdated(&registry).is_empty(), "told once");
    // The default is nothing to a project with its own.
    registry.set_default(&new).expect("default");
    assert!(watch.outdated(&registry).is_empty());
    registry.choose("/p", &kind, None, None).expect("choose");
    assert_eq!(watch.outdated(&registry), told);
}

#[test]
fn who_asks_for_a_project_waits_for_its_first_check_only() {
    let watch = Watch::default();
    let long = Duration::from_secs(20);
    // Nothing goes on: no waiting.
    let start = Instant::now();
    watch.wait_checked("/work/app", long);
    assert!(start.elapsed() < Duration::from_secs(5));

    // Two windows opened it; the answer comes once both checks are done.
    let first = watch.start_checking(Path::new("/work/app"));
    let second = watch.start_checking(Path::new("/work/app"));
    let start = Instant::now();
    watch.wait_checked("/work/other", long);
    assert!(start.elapsed() < Duration::from_secs(5), "another project");
    let asking = {
        let watch = watch.clone();
        std::thread::spawn(move || watch.wait_checked("/work/app", long))
    };
    drop(first);
    watch.wait_checked("/work/app", Duration::from_millis(50));
    assert!(!asking.is_finished(), "the second still goes on");
    drop(second);
    asking.join().expect("answered");
    assert!(start.elapsed() < long);

    // A check that hangs holds nobody for longer than the limit.
    let _hangs = watch.start_checking(Path::new("/work/app"));
    watch.wait_checked("/work/app", Duration::from_millis(50));
}
