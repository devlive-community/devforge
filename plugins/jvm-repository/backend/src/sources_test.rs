use std::fs;
use std::path::Path;

use serde_json::json;

use super::{Coordinates, check_sha1, checksum, local, parse_sha1};
use crate::index::build;

fn guava() -> Coordinates {
    Coordinates {
        group: "com.google.guava".into(),
        artifact: "guava".into(),
        version: "33.0.0-jre".into(),
    }
}

fn touch(path: &Path) {
    fs::create_dir_all(path.parent().expect("parent")).expect("dir");
    fs::write(path, "").expect("file");
}

#[test]
fn a_sources_jar_has_its_place_in_the_maven_layout() {
    let coordinates = guava();
    coordinates.check().expect("plain");
    assert_eq!(
        coordinates.url(),
        "https://repo.maven.apache.org/maven2/com/google/guava/guava/33.0.0-jre/guava-33.0.0-jre-sources.jar"
    );
    assert_eq!(
        coordinates.kept(),
        "sources/com/google/guava/guava/33.0.0-jre/guava-33.0.0-jre-sources.jar"
    );
    for bad in ["../x", "a/b", ""] {
        let wrong = Coordinates {
            version: bad.into(),
            ..guava()
        };
        assert_eq!(
            wrong.check().expect_err(bad).code(),
            "jvm-repository.coordinates-invalid"
        );
    }
}

#[test]
fn sources_on_this_machine_come_from_the_index_or_earlier_downloads() {
    let dir = tempfile::tempdir().expect("dir");
    let repo = dir.path().join("repo");
    let data = dir.path().join("data");
    let version = repo.join("com/google/guava/guava/33.0.0-jre");
    touch(&version.join("guava-33.0.0-jre.jar"));
    let index = build(&repo, &dir.path().join("none"));
    assert_eq!(local(&index, Some(&data), &guava()), None);

    let kept = data.join(guava().kept());
    touch(&kept);
    assert_eq!(local(&index, Some(&data), &guava()), Some(kept));

    let sources = version.join("guava-33.0.0-jre-sources.jar");
    touch(&sources);
    let index = build(&repo, &dir.path().join("none"));
    assert_eq!(local(&index, Some(&data), &guava()), Some(sources));
}

#[test]
fn downloads_are_checked_against_the_strongest_published_checksum() {
    let sha512 = "A".repeat(128);
    let sha256 = "b".repeat(64);
    let mut both = |url: &str| -> devforge_base::Result<Option<String>> {
        Ok(if url.ends_with(".sha512") {
            Some(format!("{sha512}  file.jar\n"))
        } else if url.ends_with(".sha256") {
            Some(sha256.clone())
        } else {
            None
        })
    };
    assert_eq!(
        checksum("u", &mut both).expect("sum"),
        Some(json!({ "algorithm": "sha512", "value": "a".repeat(128) }))
    );
    let mut sha256_only = |url: &str| -> devforge_base::Result<Option<String>> {
        Ok(url.ends_with(".sha256").then(|| sha256.clone()))
    };
    assert_eq!(
        checksum("u", &mut sha256_only).expect("sum"),
        Some(json!({ "algorithm": "sha256", "value": sha256 }))
    );
    let mut garbled =
        |_: &str| -> devforge_base::Result<Option<String>> { Ok(Some("<html>".into())) };
    assert_eq!(checksum("u", &mut garbled).expect("none"), None);
}

#[test]
fn a_download_without_a_stronger_checksum_is_checked_against_its_sha1() {
    // SHA-1 of "abc".
    let abc = "a9993e364706816aba3e25717850c26c9cd0d89d";
    assert_eq!(
        parse_sha1(&format!("{}  x.jar", abc.to_uppercase())).as_deref(),
        Some(abc)
    );
    assert_eq!(parse_sha1("<html>"), None);
    let dir = tempfile::tempdir().expect("dir");
    let file = dir.path().join("x-sources.jar");
    fs::write(&file, "abc").expect("write");
    check_sha1(&file, abc).expect("matches");
    assert!(file.is_file());
    let wrong = check_sha1(&file, &"0".repeat(40)).expect_err("differs");
    assert_eq!(wrong.code(), "jvm-repository.checksum-mismatch");
    assert!(!file.exists(), "a corrupt download is removed");
}
