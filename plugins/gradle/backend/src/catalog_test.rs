use serde_json::json;

use super::{Query, Release, majors, packages, parse_releases, resolve};

fn entry(version: &str) -> serde_json::Value {
    json!({
        "version": version,
        "snapshot": false, "nightly": false, "releaseNightly": false, "broken": false,
        "rcFor": "", "milestoneFor": "",
        "downloadUrl": format!("https://services.gradle.org/distributions/gradle-{version}-bin.zip"),
        "checksumUrl": format!("https://services.gradle.org/distributions/gradle-{version}-bin.zip.sha256"),
        "checksum": "AB".repeat(32),
    })
}

fn list(extra: impl FnOnce(&mut Vec<serde_json::Value>)) -> String {
    let mut all = vec![
        entry("10.0.0-milestone-1"),
        entry("9.10.0-rc-2"),
        entry("9.10.0-rc-1"),
        entry("9.9.3"),
        entry("9.9.0-rc-1"),
        entry("8.14.8"),
        entry("8.10"),
        entry("4.0"),
        entry("3.5.1"),
    ];
    extra(&mut all);
    serde_json::to_string(&all).expect("json")
}

fn texts(list: &[Release]) -> Vec<&str> {
    list.iter().map(|r| r.version.text.as_str()).collect()
}

#[test]
fn releases_from_4_0_and_newer_pre_releases_come_newest_first() {
    let releases = parse_releases(&list(|all| {
        let mut snapshot = entry("9.11.0-20261208014900+0000");
        snapshot["snapshot"] = json!(true);
        let mut broken = entry("8.11");
        broken["broken"] = json!(true);
        let mut nightly = entry("10.0.0-20261206");
        nightly["nightly"] = json!(true);
        all.extend([snapshot, broken, nightly]);
    }))
    .expect("releases");
    assert_eq!(
        texts(&releases),
        vec![
            "10.0.0-milestone-1",
            "9.10.0-rc-2",
            "9.10.0-rc-1",
            "9.9.3",
            "8.14.8",
            "8.10",
            "4.0"
        ]
    );
    assert_eq!(releases[3].checksum, "ab".repeat(32), "lowercase");
}

#[test]
fn an_unreadable_list_is_an_error() {
    let error = parse_releases("<html/>").expect_err("invalid");
    assert_eq!(error.code(), "gradle.catalog-invalid");
    let error = parse_releases("[]").expect_err("empty");
    assert_eq!(error.code(), "gradle.catalog-invalid");
}

#[test]
fn majors_are_early_access_while_only_pre_released() {
    let releases = parse_releases(&list(|_| {})).expect("releases");
    let found: Vec<(u64, bool)> = majors(&releases)
        .into_iter()
        .map(|m| (m.major, m.early_access))
        .collect();
    assert_eq!(found, vec![(10, true), (9, false), (8, false), (4, false)]);
}

#[test]
fn packages_match_a_version_prefix_releases_first() {
    let releases = parse_releases(&list(|_| {})).expect("releases");
    let ids = |query: Query| -> Vec<String> {
        packages(&releases, &query)
            .into_iter()
            .map(|p| p.id)
            .collect()
    };
    let version = |v: &str| Query {
        version: Some(v.into()),
        ..Query::default()
    };
    assert_eq!(
        ids(version("9")),
        vec!["9.9.3", "9.10.0-rc-2", "9.10.0-rc-1"]
    );
    assert_eq!(ids(version("8.10")), vec!["8.10"]);
    assert_eq!(ids(Query::default())[0], "9.9.3");
    let other = Query {
        vendors: vec!["apache".into()],
        ..Query::default()
    };
    assert!(ids(other).is_empty());

    let json = serde_json::to_value(&packages(&releases, &version("10"))[0]).expect("json");
    assert_eq!(json["vendorName"], "Gradle");
    assert_eq!(json["earlyAccess"], true);
}

#[test]
fn a_release_resolves_to_its_distribution_and_checksum() {
    let releases = parse_releases(&list(|_| {})).expect("releases");
    let resolved = resolve(&releases, "8.10").expect("resolved");
    assert_eq!(
        resolved.url,
        "https://services.gradle.org/distributions/gradle-8.10-bin.zip"
    );
    assert_eq!(resolved.filename, "gradle-8.10-bin.zip");
    assert_eq!(resolved.checksum_type, "sha256");
    assert_eq!(resolved.checksum, "ab".repeat(32));
    let unknown = resolve(&releases, "1.0").expect_err("unknown");
    assert_eq!(unknown.code(), "gradle.package-unknown");
}
