use super::*;

fn newest_of(current: &str, versions: &[&str]) -> Option<String> {
    let versions: Vec<String> = versions.iter().map(ToString::to_string).collect();
    newest(current, &versions)
}

#[test]
fn versions_are_read_from_the_metadata() {
    let metadata = "<metadata><versioning><latest>2.0</latest><versions>\n<version>1.0</version>\n<version> 2.0 </version></versions></versioning></metadata>";
    assert_eq!(versions(metadata), ["1.0", "2.0"]);
    assert_eq!(
        metadata_url("org.example.a", "b"),
        "https://repo.maven.apache.org/maven2/org/example/a/b/maven-metadata.xml"
    );
}

#[test]
fn releases_are_offered_to_those_who_use_releases() {
    let all = [
        "1.2",
        "1.10",
        "2.0-rc1",
        "2.0-M2",
        "1.9.Final",
        "3.0-SNAPSHOT",
        "20040616",
    ];
    assert_eq!(newest_of("1.2", &all).as_deref(), Some("1.10"));
    assert_eq!(newest_of("1.10", &all), None);
    assert_eq!(newest_of("2.0-M1", &all).as_deref(), Some("2.0-rc1"));
    assert_eq!(newest_of("9", &all), None);
}

#[test]
fn a_variant_stays_the_same() {
    let all = ["32.0-jre", "33.0-android", "33.0-jre"];
    assert_eq!(newest_of("32.0-jre", &all).as_deref(), Some("33.0-jre"));
    assert_eq!(newest_of("33.0-jre", &all), None);
}

#[test]
fn a_shared_version_goes_as_far_as_all_who_share_it() {
    let one = |artifact: &str, start| Declared {
        group: "g".into(),
        artifact: artifact.into(),
        version: "1.0".into(),
        path: "/p/pom.xml".into(),
        start,
        end: start + 3,
    };
    let known = |artifact: &str, versions: &[&str]| {
        let versions = versions.iter().map(ToString::to_string).collect();
        (("g".to_string(), artifact.to_string()), versions)
    };
    let versions = BTreeMap::from([
        known("a", &["1.0", "1.1", "1.2"]),
        known("b", &["1.0", "1.1"]),
        known("c", &["1.0"]),
    ]);
    let declared = [
        one("a", 5),
        one("b", 5),
        one("private", 5),
        one("a", 50),
        one("c", 50),
    ];
    assert_eq!(
        updates(Path::new("/p"), &declared, &versions),
        [json!({
            "names": ["g:a", "g:b"], "version": "1.0", "latest": "1.1",
            "path": "/p/pom.xml", "file": "pom.xml", "start": 5, "end": 8,
        })]
    );
}
