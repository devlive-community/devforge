use std::cell::Cell;

use serde_json::json;

use super::{
    API, Cache, Machine, Query, VENDORS, majors_url, packages_url, parse_majors, parse_packages,
    parse_resolved, resolve_url,
};

fn mac() -> Machine {
    Machine {
        os: "macos".into(),
        arch: "aarch64".into(),
    }
}

/// A package as the catalog describes it.
fn raw(distribution: &str, java_version: &str, major: u32, term: &str) -> serde_json::Value {
    json!({
        "id": format!("{distribution}-{java_version}"),
        "archive_type": "tar.gz",
        "distribution": distribution,
        "major_version": major,
        "java_version": java_version,
        "release_status": "ga",
        "term_of_support": term,
        "operating_system": "macos",
        "architecture": "aarch64",
        "package_type": "jdk",
        "javafx_bundled": false,
        "directly_downloadable": true,
        "filename": format!("{distribution}-{java_version}.tar.gz"),
        "free_use_in_production": true,
        "size": 199_772_678,
        "feature": []
    })
}

fn answer(items: Vec<serde_json::Value>) -> String {
    json!({ "result": items, "message": "" }).to_string()
}

#[test]
fn every_vendor_has_a_distinct_name_and_catalog_name() {
    let mut ids: Vec<&str> = VENDORS.iter().map(|v| v.id).collect();
    let mut catalog: Vec<&str> = VENDORS.iter().map(|v| v.catalog).collect();
    ids.sort_unstable();
    ids.dedup();
    catalog.sort_unstable();
    catalog.dedup();
    assert_eq!(ids.len(), VENDORS.len());
    assert_eq!(catalog.len(), VENDORS.len());
}

#[test]
fn the_default_query_asks_for_this_machine_s_latest_releases() {
    let url = packages_url(&Query::default(), &mac());
    assert!(url.starts_with(&format!(
        "{API}/packages?distribution=temurin&distribution=zulu"
    )));
    assert!(url.contains("&distribution=sap_machine&"), "{url}");
    for part in [
        "operating_system=macos",
        "architecture=aarch64",
        "archive_type=tar.gz",
        "package_type=jdk",
        "release_status=ga",
        "latest=available",
    ] {
        assert!(url.contains(part), "{part} in {url}");
    }
    assert!(!url.contains("version="));
    assert!(!url.contains("lib_c_type"));
}

#[test]
fn a_query_narrows_vendors_versions_and_the_machine() {
    let query = Query {
        vendors: vec!["sapmachine".into(), "zulu".into(), "nobody".into()],
        version: Some(" 21.0.5+11 ".into()),
        early_access: true,
        package_type: Some("jre".into()),
        javafx: Some(true),
        all_builds: true,
        os: Some("linux".into()),
        arch: Some("x64".into()),
        ..Query::default()
    };
    let url = packages_url(&query, &mac());
    assert_eq!(
        url,
        format!(
            "{API}/packages?distribution=sap_machine&distribution=zulu&version=21.0.5%2B11\
             &operating_system=linux&architecture=x64&archive_type=tar.gz&lib_c_type=glibc\
             &package_type=jre&release_status=ea&javafx_bundled=true"
        )
    );
    let windows = Query {
        os: Some("windows".into()),
        ..Query::default()
    };
    assert!(packages_url(&windows, &mac()).contains("archive_type=zip"));
}

#[test]
fn packages_are_read_in_our_names_newest_version_first() {
    let mut fx = raw("zulu", "21.0.13.1", 21, "lts");
    fx["javafx_bundled"] = json!(true);
    fx["id"] = json!("zulu-fx");
    let mut not_direct = raw("oracle", "25.0.1+8", 25, "lts");
    not_direct["directly_downloadable"] = json!(false);
    let text = answer(vec![
        raw("zulu", "21.0.13.1+2", 21, "lts"),
        raw("temurin", "17.0.21.1+2", 17, "lts"),
        raw("sap_machine", "25.0.5", 25, "LTS"),
        raw("temurin", "21.0.13.1+2", 21, "lts"),
        raw("temurin", "26.0.2.1+1", 26, "sts"),
        fx,
        not_direct,
        raw("some_other_build", "21.0.1", 21, "lts"),
        raw("temurin", "not a version", 21, "lts"),
        json!({ "id": "broken" }),
    ]);
    let packages = parse_packages(&text, false).expect("packages");
    let summary: Vec<(String, String, Vec<String>)> = packages
        .iter()
        .map(|p| (p.vendor.clone(), p.version.clone(), p.features.clone()))
        .collect();
    assert_eq!(
        summary,
        vec![
            ("temurin".into(), "26.0.2.1+1".into(), vec![]),
            ("sapmachine".into(), "25.0.5".into(), vec![]),
            ("temurin".into(), "21.0.13.1+2".into(), vec![]),
            ("zulu".into(), "21.0.13.1+2".into(), vec![]),
            (
                "zulu".into(),
                "21.0.13.1".into(),
                vec!["javafx".to_string()]
            ),
            ("temurin".into(), "17.0.21.1+2".into(), vec![]),
        ]
    );
    let sap = &packages[1];
    assert_eq!(sap.vendor_name, "SapMachine");
    assert_eq!(sap.support, "lts");
    assert_eq!(sap.arch, "aarch64");
    assert_eq!(sap.size, 199_772_678);
    assert!(sap.free_for_production && !sap.early_access);

    let lts = parse_packages(&text, true).expect("lts");
    assert!(lts.iter().all(|p| p.support == "lts"));
    assert_eq!(lts.len(), 5);
}

#[test]
fn unreadable_answers_are_reported() {
    for text in ["not json", "{\"message\":\"\"}", "{\"result\":{}}"] {
        let error = parse_packages(text, false).expect_err(text);
        assert_eq!(error.code(), "jdk.catalog-invalid", "{text}");
    }
}

#[test]
fn java_versions_are_listed_newest_first() {
    let text = answer(vec![
        json!({ "major_version": 21, "term_of_support": "LTS", "release_status": "ga" }),
        json!({ "major_version": 28, "term_of_support": "STS", "release_status": "ea" }),
        json!({ "major_version": 25, "term_of_support": "LTS", "release_status": "ga" }),
        json!({ "major_version": "x" }),
    ]);
    let majors = parse_majors(&text).expect("majors");
    let summary: Vec<(u32, &str, bool)> = majors
        .iter()
        .map(|m| (m.major, m.support.as_str(), m.early_access))
        .collect();
    assert_eq!(
        summary,
        vec![(28, "sts", true), (25, "lts", false), (21, "lts", false)]
    );
    assert!(majors_url().starts_with(&format!("{API}/major_versions?")));
}

#[test]
fn a_package_resolves_to_its_download_and_checksum() {
    let text = json!({ "result": [{
        "filename": "OpenJDK21U-jdk_aarch64_mac_hotspot_21.0.13.1_2.tar.gz",
        "direct_download_uri": "https://example.com/jdk.tar.gz",
        "signature_uri": "https://example.com/jdk.tar.gz.sig",
        "checksum_uri": "https://example.com/jdk.tar.gz.sha256.txt",
        "checksum": "48067f2b7c958ed104a9d8a5749be7d25220b0a356b4d2d1bcfaab3e16ad0b14",
        "checksum_type": "SHA256"
    }] })
    .to_string();
    let resolved = parse_resolved("abc", &text).expect("resolved");
    assert_eq!(resolved.url, "https://example.com/jdk.tar.gz");
    assert_eq!(resolved.checksum_type.as_deref(), Some("sha256"));
    assert_eq!(
        resolved.checksum_url.as_deref(),
        Some("https://example.com/jdk.tar.gz.sha256.txt")
    );
    assert_eq!(resolve_url("a b"), format!("{API}/ids/a%20b"));

    // No checksum: only where to read it.
    let text = json!({ "result": [{
        "filename": "x.zip", "direct_download_uri": "https://example.com/x.zip",
        "checksum": "", "checksum_type": "sha256", "checksum_uri": "https://example.com/x.sha256"
    }] })
    .to_string();
    let resolved = parse_resolved("x", &text).expect("resolved");
    assert_eq!(resolved.checksum, None);
    assert_eq!(resolved.checksum_type, None);

    let error = parse_resolved("gone", &answer(vec![])).expect_err("unknown");
    assert_eq!(error.code(), "jdk.package-unknown");
}

#[test]
fn answers_are_kept_for_a_while() {
    let mut cache = Cache::default();
    let calls = Cell::new(0);
    let fetch = |url: &str| {
        calls.set(calls.get() + 1);
        Ok(format!("answer for {url}"))
    };
    assert_eq!(cache.get("u", fetch).expect("first"), "answer for u");
    assert_eq!(cache.get("u", fetch).expect("kept"), "answer for u");
    assert_eq!(calls.get(), 1);
    cache.get("v", fetch).expect("other");
    assert_eq!(calls.get(), 2);
    // A failure is not kept.
    let mut failing = Cache::default();
    assert!(
        failing
            .get("u", |_| Err(devforge_base::Error::new("download.network")))
            .is_err()
    );
    assert_eq!(failing.get("u", fetch).expect("retried"), "answer for u");
}
