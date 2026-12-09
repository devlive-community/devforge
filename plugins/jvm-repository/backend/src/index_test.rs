use std::cmp::Ordering;
use std::fs;
use std::path::Path;

use super::{Index, build, compare, gradle_cache, maven_repository};

fn touch(path: &Path) {
    fs::create_dir_all(path.parent().expect("parent")).expect("dir");
    fs::write(path, "").expect("file");
}

#[test]
fn versions_compare_as_people_read_them() {
    assert_eq!(compare("1.10.0", "1.9.3"), Ordering::Greater);
    assert_eq!(compare("2.0", "2.0.0"), Ordering::Equal);
    assert_eq!(compare("1.0", "1.0-rc1"), Ordering::Greater);
    assert_eq!(compare("1.0-beta", "1.0-alpha"), Ordering::Greater);
    assert_eq!(compare("33.0.0-jre", "32.1.3-jre"), Ordering::Greater);
}

#[test]
fn the_maven_repository_may_be_moved_in_settings() {
    let dir = tempfile::tempdir().expect("dir");
    let home = dir.path();
    assert_eq!(maven_repository(home), home.join(".m2/repository"));
    fs::create_dir_all(home.join(".m2")).expect("dir");
    fs::write(
        home.join(".m2/settings.xml"),
        "<settings><localRepository>${user.home}/repo</localRepository></settings>",
    )
    .expect("settings");
    assert_eq!(maven_repository(home), home.join("repo"));
}

#[test]
fn maven_and_gradle_artifacts_are_indexed_with_their_files() {
    let dir = tempfile::tempdir().expect("dir");
    let home = dir.path();
    let maven = maven_repository(home);
    let guava = maven.join("com/google/guava/guava");
    touch(&guava.join("33.0.0-jre/guava-33.0.0-jre.jar"));
    touch(&guava.join("33.0.0-jre/guava-33.0.0-jre-sources.jar"));
    touch(&guava.join("33.0.0-jre/guava-33.0.0-jre.pom"));
    touch(&guava.join("9.0/guava-9.0.pom"));
    touch(&maven.join("org/example/parent/1/parent-1.pom"));
    touch(&maven.join(".cache/x/y/1/y-1.jar"));
    let gradle = gradle_cache(home);
    touch(&gradle.join("org.slf4j/slf4j-api/2.0.9/abc/slf4j-api-2.0.9.jar"));
    touch(&gradle.join("org.slf4j/slf4j-api/2.0.9/def/slf4j-api-2.0.9-javadoc.jar"));

    let index = build(&maven, &gradle);
    let names: Vec<String> = index
        .artifacts
        .iter()
        .map(|a| format!("{}:{}", a.group, a.artifact))
        .collect();
    assert_eq!(
        names,
        [
            "com.google.guava:guava",
            "org.example:parent",
            "org.slf4j:slf4j-api"
        ]
    );

    let guava = index.get("com.google.guava", "guava").expect("guava");
    let versions: Vec<&str> = guava.versions.iter().map(|v| v.version.as_str()).collect();
    assert_eq!(versions, ["33.0.0-jre", "9.0"], "newest first");
    assert!(guava.versions[0].jar.is_some() && guava.versions[0].sources.is_some());
    assert!(guava.versions[1].jar.is_none());
    let slf4j = index.get("org.slf4j", "slf4j-api").expect("slf4j");
    assert!(slf4j.versions[0].jar.is_some() && slf4j.versions[0].javadoc.is_some());
    assert!(index.get("org.slf4j", "nope").is_none());

    let kept = dir.path().join("data/index.json");
    index.save(&kept).expect("save");
    let loaded = Index::load(&kept).expect("load");
    assert_eq!(loaded, index);
    assert!(!loaded.stale());
    assert!(
        Index {
            format: 0,
            ..loaded.clone()
        }
        .stale()
    );
    assert!(Index { built: 0, ..loaded }.stale());
}

#[test]
fn search_finds_every_word_and_ranks_the_named_artifact_first() {
    let dir = tempfile::tempdir().expect("dir");
    let maven = dir.path().join("repo");
    for (group, artifact) in [
        ("com/google/guava", "guava"),
        ("com/google/guava", "guava-testlib"),
        ("org/example", "my-guava-tools"),
        ("org/junit/jupiter", "junit-jupiter-api"),
    ] {
        touch(&maven.join(format!("{group}/{artifact}/1/{artifact}-1.pom")));
    }
    let index = build(&maven, &dir.path().join("none"));
    let found = |text: &str| -> Vec<String> {
        index
            .search(text, 10)
            .iter()
            .map(|a| a.artifact.clone())
            .collect()
    };
    assert_eq!(found("guava"), ["guava", "guava-testlib", "my-guava-tools"]);
    assert_eq!(found("google guava"), ["guava", "guava-testlib"]);
    assert_eq!(found("org.junit:jupiter"), ["junit-jupiter-api"]);
    assert!(found("  ").is_empty());
    assert_eq!(index.search("guava", 1).len(), 1);
}
