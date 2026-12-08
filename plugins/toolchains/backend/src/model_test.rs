use std::collections::BTreeSet;
use std::path::PathBuf;

use super::{
    Arch, Toolchain, ToolchainId, ToolchainKind, ToolchainRequirement, ToolchainSource, Version,
    VersionReq,
};

fn v(text: &str) -> Version {
    Version::parse(text).expect("version")
}

fn req(text: &str) -> VersionReq {
    VersionReq::parse(text).expect("requirement")
}

fn jdk(vendor: &str, version: &str, arch: Arch) -> Toolchain {
    Toolchain::new(
        ToolchainKind::new("jdk").expect("kind"),
        Some(vendor.into()),
        v(version),
        arch,
        PathBuf::from("/jdk"),
        ToolchainSource::Manual,
    )
}

#[test]
fn kinds_are_lowercase_words() {
    for kind in ["jdk", "maven", "node", "dotnet-sdk", "python3"] {
        assert!(ToolchainKind::new(kind).is_ok(), "{kind}");
    }
    for kind in ["", "JDK", "3d", "a b", "jdk:21", "-jdk"] {
        let error = ToolchainKind::new(kind).expect_err(kind);
        assert_eq!(error.code(), "toolchain.kind-invalid");
    }
}

#[test]
fn versions_compare_by_number_then_pre_release_then_build() {
    assert!(v("21") == v("21.0.0"));
    assert!(v("21.0.5") > v("21.0.4"));
    assert!(v("21.0.10") > v("21.0.9"));
    assert!(v("17.0.12") < v("21"));
    assert!(v("22-ea") < v("22"));
    assert!(v("22-ea+5") < v("22-ea+12"));
    assert!(v("8.10-rc-1") < v("8.10-rc-2"));
    assert!(v("8.10-rc-2") < v("8.10"));
    assert!(v("21.0.5") < v("21.0.5+11"));
    assert!(v("21.0.5+9") < v("21.0.5+11"));
    assert_eq!(v("21.0.5+11").major(), 21);
    assert_eq!(v(" 3.9.9 ").to_string(), "3.9.9");
}

#[test]
fn malformed_versions_are_refused() {
    for text in [
        "",
        "abc",
        "21.",
        ".21",
        "21..1",
        "21-",
        "21+",
        "1.8.0_392",
        "21 LTS",
    ] {
        let error = Version::parse(text).expect_err(text);
        assert_eq!(error.code(), "toolchain.version-invalid", "{text}");
    }
}

#[test]
fn requirements_take_prefixes_ranges_and_exact_versions() {
    assert!(req("21").matches(&v("21.0.5+11")));
    assert!(!req("21").matches(&v("22")));
    assert!(req("3.9").matches(&v("3.9.9")));
    assert!(!req("3.9").matches(&v("3.10.0")));
    assert!(req("17+").matches(&v("21")));
    assert!(!req("17+").matches(&v("11.0.2")));
    assert!(req(">=17, <22").matches(&v("21.0.5")));
    assert!(!req(">=17, <22").matches(&v("22")));
    assert!(req(">17,<=21").matches(&v("21")));
    assert!(!req(">17,<=21").matches(&v("17")));
    assert!(req("=21.0.5+11").matches(&v("21.0.5+11")));
    assert!(!req("=21.0.5+11").matches(&v("21.0.5+9")));
    assert!(req("21.0.5+11").matches(&v("21.0.5+11")));
    assert!(req("*").matches(&v("8")));
}

#[test]
fn pre_releases_only_match_when_asked_for() {
    assert!(!req("22").matches(&v("22-ea+5")));
    assert!(!req("*").matches(&v("22-ea")));
    assert!(!req(">=21").matches(&v("23-ea")));
    assert!(req(">=22-ea").matches(&v("22-ea+5")));
    assert!(req(">=22-ea").matches(&v("22")));
}

#[test]
fn malformed_requirements_are_refused() {
    for text in ["", ">=", "21, ", "~21", ">= x"] {
        let error = VersionReq::parse(text).expect_err(text);
        assert_eq!(error.code(), "toolchain.requirement-invalid", "{text}");
    }
}

#[test]
fn architectures_take_common_spellings() {
    assert_eq!("amd64".parse::<Arch>().expect("arch"), Arch::X64);
    assert_eq!("x86_64".parse::<Arch>().expect("arch"), Arch::X64);
    assert_eq!("arm64".parse::<Arch>().expect("arch"), Arch::Aarch64);
    assert_eq!("i686".parse::<Arch>().expect("arch"), Arch::X86);
    assert_eq!("noarch".parse::<Arch>().expect("arch"), Arch::Any);
    let error = "mips".parse::<Arch>().expect_err("unknown");
    assert_eq!(error.code(), "toolchain.arch-unknown");
    assert!(Arch::Any.runs_on(Arch::host()));
    assert!(Arch::host().runs_on(Arch::host()));
}

#[test]
fn ids_are_made_from_kind_vendor_version_and_arch() {
    let toolchain = jdk("temurin", "21.0.5+11", Arch::Aarch64);
    assert_eq!(toolchain.id.as_str(), "jdk:temurin:21.0.5+11:aarch64");
    let maven = ToolchainId::of(
        &ToolchainKind::new("maven").expect("kind"),
        None,
        &v("3.9.9"),
        Arch::Any,
    );
    assert_eq!(maven.as_str(), "maven:-:3.9.9:any");
    assert!(ToolchainId::parse("maven:-:3.9.9:any").is_ok());
    for text in [
        "jdk:temurin:21",
        "jdk::21:x64",
        "JDK:a:21:x64",
        "jdk:a:x:x64",
        "jdk:a:21:mips",
    ] {
        let error = ToolchainId::parse(text).expect_err(text);
        assert_eq!(error.code(), "toolchain.id-invalid", "{text}");
    }
}

#[test]
fn toolchains_travel_as_camel_case_json() {
    let mut toolchain = jdk("zulu", "17.0.13+11", Arch::X64);
    toolchain.source = ToolchainSource::Downloaded {
        url: "https://example.com/zulu17.tar.gz".into(),
        sha256: "ab".repeat(32),
        sha512: None,
    };
    toolchain.features.insert("javafx".into());
    toolchain
        .executables
        .insert("java".into(), PathBuf::from("/jdk/bin/java"));
    let json = serde_json::to_value(&toolchain).expect("json");
    assert_eq!(json["id"], "jdk:zulu:17.0.13+11:x64");
    assert_eq!(json["version"], "17.0.13+11");
    assert_eq!(json["arch"], "x64");
    assert_eq!(json["source"]["type"], "downloaded");
    assert_eq!(json["executables"]["java"], "/jdk/bin/java");
    let back: Toolchain = serde_json::from_value(json).expect("back");
    assert_eq!(back, toolchain);

    // Providers may leave the id and the optional fields out.
    let bare: Toolchain = serde_json::from_value(serde_json::json!({
        "kind": "maven", "version": "3.9.9", "arch": "any", "home": "/maven",
        "source": { "type": "detected", "how": "PATH" }
    }))
    .expect("bare");
    assert_eq!(bare.id.as_str(), "");
    assert!(bare.vendor.is_none() && bare.features.is_empty());
}

#[test]
fn requirements_check_kind_version_vendor_features_and_arch() {
    let mut toolchain = jdk("Temurin", "21.0.5+11", Arch::host());
    toolchain.features.insert("javafx".into());
    let requirement = |json: serde_json::Value| -> ToolchainRequirement {
        serde_json::from_value(json).expect("requirement")
    };
    let host = Arch::host();
    assert!(requirement(serde_json::json!({ "kind": "jdk" })).accepts(&toolchain, host));
    assert!(
        requirement(serde_json::json!({ "kind": "jdk", "version": "21", "vendor": "temurin" }))
            .accepts(&toolchain, host)
    );
    assert!(
        requirement(serde_json::json!({ "kind": "jdk", "features": ["javafx"] }))
            .accepts(&toolchain, host)
    );
    assert!(!requirement(serde_json::json!({ "kind": "maven" })).accepts(&toolchain, host));
    assert!(
        !requirement(serde_json::json!({ "kind": "jdk", "version": "17" }))
            .accepts(&toolchain, host)
    );
    assert!(
        !requirement(serde_json::json!({ "kind": "jdk", "vendor": "zulu" }))
            .accepts(&toolchain, host)
    );
    let crac = ToolchainRequirement {
        features: BTreeSet::from(["crac".to_string()]),
        ..requirement(serde_json::json!({ "kind": "jdk" }))
    };
    assert!(!crac.accepts(&toolchain, host));
    let other = if host == Arch::X64 {
        Arch::Aarch64
    } else {
        Arch::X64
    };
    toolchain.arch = other;
    assert!(!requirement(serde_json::json!({ "kind": "jdk" })).accepts(&toolchain, host));
}
