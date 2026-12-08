use super::{Query, Version, majors, packages, parse_sha512, parse_versions, resolve};

const METADATA: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<metadata>
  <groupId>org.apache.maven</groupId>
  <artifactId>apache-maven</artifactId>
  <versioning>
    <latest>4.0.0-rc-4</latest>
    <release>4.0.0-rc-4</release>
    <versions>
      <version>3.3.9</version>
      <version>3.5.0-alpha-1</version>
      <version>3.5.2</version>
      <version>3.5.3</version>
      <version>3.8.8</version>
      <version>3.9.10</version>
      <version>3.9.9</version>
      <version>4.0.0-alpha-13</version>
      <version>4.0.0-rc-10</version>
      <version>4.0.0-rc-4</version>
    </versions>
  </versioning>
</metadata>"#;

fn texts(list: &[Version]) -> Vec<&str> {
    list.iter().map(|v| v.text.as_str()).collect()
}

#[test]
fn versions_are_releases_from_3_5_3_and_newer_pre_releases_newest_first() {
    let versions = parse_versions(METADATA).expect("versions");
    assert_eq!(
        texts(&versions),
        vec![
            "4.0.0-rc-10",
            "4.0.0-rc-4",
            "4.0.0-alpha-13",
            "3.9.10",
            "3.9.9",
            "3.8.8",
            "3.5.3"
        ]
    );
}

#[test]
fn a_pre_release_older_than_a_release_is_left_out() {
    let xml = "<versions><version>4.0.0-rc-1</version><version>4.0.0</version>\
               <version>3.9.9</version></versions>";
    assert_eq!(
        texts(&parse_versions(xml).expect("versions")),
        vec!["4.0.0", "3.9.9"]
    );
}

#[test]
fn an_unreadable_list_is_an_error() {
    let error = parse_versions("<html>nope</html>").expect_err("invalid");
    assert_eq!(error.code(), "maven.catalog-invalid");
}

#[test]
fn majors_are_early_access_while_only_pre_released() {
    let versions = parse_versions(METADATA).expect("versions");
    let found: Vec<(u64, bool)> = majors(&versions)
        .into_iter()
        .map(|m| (m.major, m.early_access))
        .collect();
    assert_eq!(found, vec![(4, true), (3, false)]);
}

#[test]
fn packages_match_a_version_prefix_releases_first() {
    let versions = parse_versions(METADATA).expect("versions");
    let ids = |query: Query| -> Vec<String> {
        packages(&versions, &query)
            .into_iter()
            .map(|p| p.id)
            .collect()
    };
    let version = |v: &str| Query {
        version: Some(v.into()),
        ..Query::default()
    };
    assert_eq!(ids(version("3.9")), vec!["3.9.10", "3.9.9"]);
    assert_eq!(ids(version("3.9.9")), vec!["3.9.9"]);
    assert_eq!(ids(version("4"))[0], "4.0.0-rc-10");
    assert_eq!(ids(Query::default())[0], "3.9.10");
    let other = Query {
        vendors: vec!["temurin".into()],
        ..Query::default()
    };
    assert!(ids(other).is_empty());

    let package = &packages(&versions, &version("4.0.0-rc-4"))[0];
    let json = serde_json::to_value(package).expect("json");
    assert_eq!(json["vendorName"], "Apache Maven");
    assert_eq!(json["arch"], "any");
    assert_eq!(json["earlyAccess"], true);
}

#[test]
fn a_checksum_file_may_name_its_file_after_the_digest() {
    let hex = "AB".repeat(64);
    assert_eq!(
        parse_sha512(&format!("{hex}  apache-maven-3.9.9-bin.tar.gz\n")),
        Some("ab".repeat(64))
    );
    assert_eq!(parse_sha512("abc"), None);
    assert_eq!(parse_sha512(""), None);
}

#[test]
fn the_checksum_comes_from_central_else_the_archive() {
    let hex = "0f".repeat(64);
    let mut asked = Vec::new();
    let resolved = resolve("3.6.3", false, |url| {
        asked.push(url.to_string());
        Ok(url.contains("archive.apache.org").then(|| hex.clone()))
    })
    .expect("resolved");
    assert_eq!(
        asked,
        vec![
            "https://repo.maven.apache.org/maven2/org/apache/maven/apache-maven/3.6.3/apache-maven-3.6.3-bin.tar.gz.sha512",
            "https://archive.apache.org/dist/maven/maven-3/3.6.3/binaries/apache-maven-3.6.3-bin.tar.gz.sha512",
        ]
    );
    assert_eq!(
        resolved.url,
        "https://repo.maven.apache.org/maven2/org/apache/maven/apache-maven/3.6.3/apache-maven-3.6.3-bin.tar.gz"
    );
    assert_eq!(resolved.filename, "apache-maven-3.6.3-bin.tar.gz");
    assert_eq!(resolved.checksum_type, "sha512");
    assert_eq!(resolved.checksum, hex);

    let zip = resolve("3.9.9", true, |_| Ok(Some(hex.clone()))).expect("zip");
    assert_eq!(zip.filename, "apache-maven-3.9.9-bin.zip");

    let missing = resolve("3.9.9", false, |_| Ok(None)).expect_err("none");
    assert_eq!(missing.code(), "maven.checksum-unavailable");
    let unknown = resolve("latest", false, |_| Ok(None)).expect_err("unknown");
    assert_eq!(unknown.code(), "maven.package-unknown");
}
