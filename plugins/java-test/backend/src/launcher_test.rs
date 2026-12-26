use std::fs;
use std::path::PathBuf;

use super::{
    LAUNCHER_JAR, has_launcher, junit4_version, local_jar, maven_repository, parse_sha256, plain,
    platform_version, runs_on_vintage, url,
};

#[test]
fn the_platform_version_comes_from_the_engine_jar() {
    let classpath = vec![
        PathBuf::from("/r/junit-jupiter-api-5.10.2.jar"),
        PathBuf::from("/r/junit-platform-engine-1.10.2.jar"),
    ];
    assert_eq!(platform_version(&classpath).as_deref(), Some("1.10.2"));
    assert!(!has_launcher(&classpath));
    assert!(has_launcher(&[PathBuf::from(
        "/r/junit-platform-launcher-1.10.2.jar"
    )]));
    assert_eq!(
        platform_version(&[PathBuf::from("/r/junit-4.13.jar")]),
        None
    );
}

#[test]
fn a_launcher_is_found_in_maven_gradle_or_the_plugin_data() {
    let dir = tempfile::tempdir().expect("dir");
    let home = dir.path().join("home");
    let maven = home.join(".m2/repository");
    let data = dir.path().join("data");
    assert_eq!(
        local_jar(LAUNCHER_JAR, "1.10.2", &maven, &home, Some(&data)),
        None
    );

    let kept = data.join("launchers/junit-platform-launcher-1.10.2.jar");
    fs::create_dir_all(kept.parent().expect("parent")).expect("dir");
    fs::write(&kept, "jar").expect("jar");
    assert_eq!(
        local_jar(LAUNCHER_JAR, "1.10.2", &maven, &home, Some(&data)),
        Some(kept)
    );

    let gradle = home.join(".gradle/caches/modules-2/files-2.1/org.junit.platform/junit-platform-launcher/1.10.2/abc/junit-platform-launcher-1.10.2.jar");
    fs::create_dir_all(gradle.parent().expect("parent")).expect("dir");
    fs::write(&gradle, "jar").expect("jar");
    assert_eq!(
        local_jar(LAUNCHER_JAR, "1.10.2", &maven, &home, Some(&data)),
        Some(gradle)
    );

    let in_maven = maven.join(
        "org/junit/platform/junit-platform-launcher/1.10.2/junit-platform-launcher-1.10.2.jar",
    );
    fs::create_dir_all(in_maven.parent().expect("parent")).expect("dir");
    fs::write(&in_maven, "jar").expect("jar");
    assert_eq!(
        local_jar(LAUNCHER_JAR, "1.10.2", &maven, &home, Some(&data)),
        Some(in_maven)
    );
    assert_eq!(
        local_jar(LAUNCHER_JAR, "../1", &maven, &home, Some(&data)),
        None
    );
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
    assert_eq!(
        maven_repository(home),
        PathBuf::from(format!("{}/repo", home.display()))
    );
}

#[test]
fn downloads_come_from_central_with_its_checksum() {
    assert_eq!(
        url(LAUNCHER_JAR, "6.0.1"),
        "https://repo.maven.apache.org/maven2/org/junit/platform/junit-platform-launcher/6.0.1/junit-platform-launcher-6.0.1.jar"
    );
    let sum = "AB".repeat(32);
    assert_eq!(
        parse_sha256(&format!("{sum}  junit.jar\n")).expect("sum"),
        "ab".repeat(32)
    );
    assert!(parse_sha256("nope").is_err());
    assert!(plain("1.10.2") && plain("6.0.0-M1") && !plain("1/2") && !plain(""));
}

#[test]
fn junit_4_runs_on_the_vintage_engine_from_4_12_on() {
    let version = |jar: &str| junit4_version(&[PathBuf::from(jar)]);
    assert_eq!(version("/r/junit-4.13.2.jar").as_deref(), Some("4.13.2"));
    assert_eq!(version("/r/junit-jupiter-api-5.10.2.jar"), None);
    for (version, runs) in [
        ("4.13.2", true),
        ("4.12", true),
        ("4.13-beta-3", true),
        ("4.11", false),
        ("3.8.1", false),
    ] {
        assert_eq!(runs_on_vintage(version), runs, "{version}");
    }
}
