use std::fs;
use std::path::Path;

use super::{mise, read, sdkmanrc, tool_versions, wrapper};

fn write(root: &Path, name: &str, text: &str) {
    let path = root.join(name);
    fs::create_dir_all(path.parent().expect("parent")).expect("dir");
    fs::write(path, text).expect("write");
}

/// `(file, version, recommended)` of each requirement.
fn summary(root: &Path) -> Vec<(String, String, Option<String>)> {
    read(root)
        .into_iter()
        .map(|r| (r.source.file, r.version, r.recommended))
        .collect()
}

#[test]
fn the_wrapper_names_its_version_in_the_url() {
    let text = "distributionBase=GRADLE_USER_HOME\ndistributionSha256Sum=abc\ndistributionUrl=https\\://services.gradle.org/distributions/gradle-8.10-bin.zip\n";
    assert_eq!(wrapper(text).map(|(v, _)| v), Some("8.10".to_string()));
    let all = "distributionUrl=https\\://x/gradle-9.0-rc-1-all.zip";
    assert_eq!(wrapper(all).map(|(v, _)| v), Some("9.0-rc-1".to_string()));
    assert_eq!(
        wrapper("distributionUrl=https://x/apache-maven-3.9.6-bin.zip"),
        None
    );
}

#[test]
fn version_files_pin_a_version() {
    assert_eq!(
        sdkmanrc("java=21.0.2-tem\ngradle=8.10\n"),
        Some(("8.10".into(), "gradle=8.10".into()))
    );
    assert_eq!(
        tool_versions("java temurin-21\ngradle 8.9\n"),
        Some(("8.9".into(), "gradle 8.9".into()))
    );
    assert_eq!(
        mise("[tools]\ngradle = \"8\"\n").map(|(v, _)| v),
        Some("8".to_string())
    );
    assert_eq!(sdkmanrc("gradle=latest"), None);
}

#[test]
fn requirements_come_strongest_first() {
    let temp = tempfile::tempdir().expect("temp");
    let root = temp.path();
    write(root, "build.gradle.kts", "plugins { java }");
    write(root, ".tool-versions", "gradle 8.9\n");
    write(
        root,
        "gradle/wrapper/gradle-wrapper.properties",
        "distributionUrl=https\\://services.gradle.org/distributions/gradle-8.10-bin.zip\n",
    );
    let found = read(root);
    assert_eq!(
        summary(root),
        vec![
            (
                "gradle/wrapper/gradle-wrapper.properties".to_string(),
                "8.10".to_string(),
                Some("8.10".to_string())
            ),
            (".tool-versions".into(), "8.9".into(), Some("8.9".into())),
        ]
    );
    let json = serde_json::to_value(&found[0]).expect("json");
    assert_eq!(json["kind"], "gradle");
    assert_eq!(json["recommended"], "8.10");
}

#[test]
fn a_build_script_alone_asks_for_any_gradle_and_nothing_for_nothing() {
    let temp = tempfile::tempdir().expect("temp");
    assert!(read(temp.path()).is_empty());
    write(temp.path(), "pom.xml", "<project/>");
    assert!(read(temp.path()).is_empty());
    write(temp.path(), "settings.gradle", "rootProject.name = 'x'");
    assert_eq!(
        summary(temp.path()),
        vec![("settings.gradle".to_string(), "*".to_string(), None)]
    );
    let json = serde_json::to_value(&read(temp.path())[0]).expect("json");
    assert!(json.get("recommended").is_none(), "nothing recommended");
}
