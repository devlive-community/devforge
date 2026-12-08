use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use super::{MVN, Places, describe, detect, verify};

/// Makes a Maven home at `home` of `version`.
fn maven(home: &Path, version: &str) -> PathBuf {
    fs::create_dir_all(home.join("bin")).expect("bin");
    fs::create_dir_all(home.join("lib")).expect("lib");
    fs::write(home.join("bin").join(MVN), "").expect("mvn");
    fs::write(
        home.join("lib").join(format!("maven-core-{version}.jar")),
        "",
    )
    .expect("core");
    home.to_path_buf()
}

fn places(home: &Path) -> Places {
    Places {
        env: BTreeMap::new(),
        home: Some(home.to_path_buf()),
        system: Vec::new(),
    }
}

/// `(how, version)` of each Maven found.
fn summary(places: &Places) -> Vec<(String, String)> {
    detect(places)
        .into_iter()
        .map(|maven| {
            let super::Source::Detected { how } = maven.source;
            (how, maven.version)
        })
        .collect()
}

#[test]
fn a_home_describes_itself_from_its_core_jar() {
    let temp = tempfile::tempdir().expect("temp");
    let home = maven(&temp.path().join("apache-maven-3.9.9"), "3.9.9");
    let found = describe(&home, "test").expect("a maven");
    assert_eq!(found.kind, "maven");
    assert_eq!(found.version, "3.9.9");
    assert_eq!(found.arch, "any");
    assert_eq!(found.executables["mvn"], home.join("bin").join(MVN));

    let json = serde_json::to_value(&found).expect("json");
    assert_eq!(
        json["source"],
        serde_json::json!({ "type": "detected", "how": "test" })
    );
}

#[test]
fn a_folder_without_the_launcher_or_the_core_is_not_maven() {
    let temp = tempfile::tempdir().expect("temp");
    let home = maven(&temp.path().join("m"), "3.9.9");
    fs::remove_file(home.join("bin").join(MVN)).expect("rm");
    assert!(describe(&home, "test").is_none());
    let other = temp.path().join("other");
    fs::create_dir_all(other.join("bin")).expect("bin");
    fs::write(other.join("bin").join(MVN), "").expect("mvn");
    assert!(describe(&other, "test").is_none());
}

#[test]
fn the_environment_the_managers_and_the_wrapper_are_searched() {
    let temp = tempfile::tempdir().expect("temp");
    let user = temp.path();
    let env_home = maven(&user.join("tools/maven"), "3.8.8");
    maven(&user.join(".sdkman/candidates/maven/3.9.6"), "3.9.6");
    maven(&user.join(".asdf/installs/maven/3.9.5"), "3.9.5");
    maven(
        &user.join(".m2/wrapper/dists/apache-maven-3.9.4-bin/abc123/apache-maven-3.9.4"),
        "3.9.4",
    );
    maven(&user.join(".devforge/toolchains/maven/4.0.0"), "4.0.0");
    let mut places = places(user);
    places
        .env
        .insert("MAVEN_HOME".into(), env_home.display().to_string());
    assert_eq!(
        summary(&places),
        vec![
            ("MAVEN_HOME".to_string(), "3.8.8".to_string()),
            ("wrapper".into(), "3.9.4".into()),
            ("sdkman".into(), "3.9.6".into()),
            ("asdf".into(), "3.9.5".into()),
            ("devforge".into(), "4.0.0".into()),
        ]
    );
}

#[cfg(unix)]
#[test]
fn a_home_reached_twice_is_listed_once_under_the_first_place() {
    let temp = tempfile::tempdir().expect("temp");
    let user = temp.path();
    let home = maven(&user.join(".sdkman/candidates/maven/3.9.6"), "3.9.6");
    std::os::unix::fs::symlink(&home, user.join(".sdkman/candidates/maven/current")).expect("link");
    let mut places = places(user);
    places
        .env
        .insert("PATH".into(), home.join("bin").display().to_string());
    assert_eq!(
        summary(&places),
        vec![("PATH".to_string(), "3.9.6".to_string())]
    );
}

#[test]
fn homebrew_keeps_the_home_in_libexec() {
    let temp = tempfile::tempdir().expect("temp");
    let cellar = temp.path().join("Cellar/maven");
    maven(&cellar.join("3.9.9/libexec"), "3.9.9");
    let mut places = places(temp.path());
    places.system.push(("homebrew".into(), cellar));
    assert_eq!(
        summary(&places),
        vec![("homebrew".to_string(), "3.9.9".to_string())]
    );
}

#[test]
fn system_folders_count_only_when_named_for_maven() {
    let temp = tempfile::tempdir().expect("temp");
    let opt = temp.path().join("opt");
    maven(&opt.join("apache-maven-3.9.9"), "3.9.9");
    maven(&opt.join("something-else"), "3.0.0");
    let mut places = places(temp.path());
    places.system.push(("system".into(), opt));
    assert_eq!(
        summary(&places),
        vec![("system".to_string(), "3.9.9".to_string())]
    );
}

#[test]
fn a_download_is_found_in_its_folder_or_its_one_subfolder() {
    let temp = tempfile::tempdir().expect("temp");
    let dir = temp.path().join("unpacked");
    maven(&dir.join("apache-maven-3.9.9"), "3.9.9");
    let found = verify(&dir).expect("found");
    assert_eq!(found.version, "3.9.9");
    assert_eq!(found.home, dir.join("apache-maven-3.9.9"));

    maven(&dir.join("apache-maven-3.9.8"), "3.9.8");
    assert_eq!(verify(&dir).expect_err("two").code(), "maven.ambiguous");
    let empty = temp.path().join("empty");
    fs::create_dir_all(&empty).expect("empty");
    assert_eq!(verify(&empty).expect_err("none").code(), "maven.not-found");
}
