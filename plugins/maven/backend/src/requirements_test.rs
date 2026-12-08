use std::fs;
use std::path::Path;

use super::{mise, pom_minimum, read, sdkmanrc, tool_versions, wrapper};

fn write(root: &Path, name: &str, text: &str) {
    let path = root.join(name);
    fs::create_dir_all(path.parent().expect("parent")).expect("dir");
    fs::write(path, text).expect("write");
}

/// `(file, version, recommended)` of each requirement.
fn summary(root: &Path) -> Vec<(String, String, String)> {
    read(root)
        .into_iter()
        .map(|r| (r.source.file, r.version, r.recommended))
        .collect()
}

#[test]
fn the_wrapper_names_its_version_in_the_url() {
    let text = "# comment\ndistributionUrl=https://repo.maven.apache.org/maven2/org/apache/maven/apache-maven/3.9.6/apache-maven-3.9.6-bin.zip\nwrapperVersion=3.3.2\n";
    assert_eq!(wrapper(text).map(|(v, _)| v), Some("3.9.6".to_string()));
    let rc = "distributionUrl=https://x/apache-maven-4.0.0-rc-4-bin.tar.gz";
    assert_eq!(wrapper(rc).map(|(v, _)| v), Some("4.0.0-rc-4".to_string()));
    assert_eq!(
        wrapper("distributionUrl=https://x/gradle-8.10-bin.zip"),
        None
    );
}

#[test]
fn version_files_pin_a_version() {
    assert_eq!(
        sdkmanrc("java=21.0.2-tem\nmaven=3.9.6\n"),
        Some(("3.9.6".into(), "maven=3.9.6".into()))
    );
    assert_eq!(
        tool_versions("java temurin-21\nmaven 3.9.5 3.8.8\n"),
        Some(("3.9.5".into(), "maven 3.9.5 3.8.8".into()))
    );
    assert_eq!(
        mise("[env]\nmaven = \"x\"\n[tools]\njava = \"21\"\nmaven = [\"3.9\", \"3.8\"]\n")
            .map(|(v, _)| v),
        Some("3.9".to_string())
    );
    assert_eq!(sdkmanrc("maven=latest"), None);
}

#[test]
fn the_pom_asks_for_a_lowest_version() {
    let enforcer =
        "<rules><requireMavenVersion><version>[3.6.3,)</version></requireMavenVersion></rules>";
    assert_eq!(
        pom_minimum(enforcer),
        Some(("3.6.3".into(), "requireMavenVersion [3.6.3,)".into()))
    );
    let bare = "<requireMavenVersion>\n  <version>3.8</version>\n</requireMavenVersion>";
    assert_eq!(pom_minimum(bare).map(|(v, _)| v), Some("3.8".to_string()));
    let prerequisites = "<prerequisites><maven>3.5.0</maven></prerequisites>";
    assert_eq!(
        pom_minimum(prerequisites).map(|(v, _)| v),
        Some("3.5.0".to_string())
    );
    assert_eq!(pom_minimum("<project/>"), None);
}

#[test]
fn requirements_come_strongest_first() {
    let temp = tempfile::tempdir().expect("temp");
    let root = temp.path();
    write(
        root,
        "pom.xml",
        "<project><prerequisites><maven>3.6.3</maven></prerequisites></project>",
    );
    write(root, ".sdkmanrc", "maven=3.9.9\n");
    write(
        root,
        ".mvn/wrapper/maven-wrapper.properties",
        "distributionUrl=https://x/apache-maven-3.9.6-bin.zip\n",
    );
    assert_eq!(
        summary(root),
        vec![
            (
                ".mvn/wrapper/maven-wrapper.properties".to_string(),
                "3.9.6".to_string(),
                "3.9.6".to_string()
            ),
            (".sdkmanrc".into(), "3.9.9".into(), "3.9.9".into()),
            ("pom.xml".into(), ">=3.6.3".into(), "3".into()),
        ]
    );
}

#[test]
fn a_pom_alone_asks_for_maven_3_and_no_pom_for_nothing() {
    let temp = tempfile::tempdir().expect("temp");
    assert!(read(temp.path()).is_empty());
    write(temp.path(), ".sdkmanrc", "java=21\n");
    assert!(read(temp.path()).is_empty());
    write(temp.path(), "pom.xml", "<project/>");
    assert_eq!(
        summary(temp.path()),
        vec![("pom.xml".to_string(), ">=3".to_string(), "3".to_string())]
    );
}
