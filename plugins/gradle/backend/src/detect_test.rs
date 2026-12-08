use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use super::{GRADLE, Places, describe, detect, verify};

/// Makes a Gradle home at `home` of `version`.
fn gradle(home: &Path, version: &str) -> PathBuf {
    fs::create_dir_all(home.join("bin")).expect("bin");
    fs::create_dir_all(home.join("lib")).expect("lib");
    fs::write(home.join("bin").join(GRADLE), "").expect("gradle");
    for jar in ["gradle-launcher-api", "gradle-core", "gradle-launcher"] {
        fs::write(home.join("lib").join(format!("{jar}-{version}.jar")), "").expect("jar");
    }
    home.to_path_buf()
}

fn places(home: &Path) -> Places {
    Places {
        env: BTreeMap::new(),
        home: Some(home.to_path_buf()),
        system: Vec::new(),
    }
}

/// `(how, version)` of each Gradle found.
fn summary(places: &Places) -> Vec<(String, String)> {
    detect(places)
        .into_iter()
        .map(|gradle| {
            let super::Source::Detected { how } = gradle.source;
            (how, gradle.version)
        })
        .collect()
}

fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter()
        .map(|(how, version)| (how.to_string(), version.to_string()))
        .collect()
}

#[test]
fn a_home_describes_itself_from_its_launcher_jar() {
    let temp = tempfile::tempdir().expect("temp");
    let home = gradle(&temp.path().join("gradle-8.10"), "8.10");
    let found = describe(&home, "test").expect("a gradle");
    assert_eq!(found.kind, "gradle");
    assert_eq!(found.version, "8.10");
    assert_eq!(found.arch, "any");
    assert_eq!(found.executables["gradle"], home.join("bin").join(GRADLE));

    let json = serde_json::to_value(&found).expect("json");
    assert_eq!(
        json["source"],
        serde_json::json!({ "type": "detected", "how": "test" })
    );
}

#[test]
fn a_folder_without_the_launcher_or_its_jar_is_not_gradle() {
    let temp = tempfile::tempdir().expect("temp");
    let home = gradle(&temp.path().join("g"), "8.10");
    fs::remove_file(home.join("bin").join(GRADLE)).expect("rm");
    assert!(describe(&home, "test").is_none());
    let other = temp.path().join("other");
    fs::create_dir_all(other.join("bin")).expect("bin");
    fs::write(other.join("bin").join(GRADLE), "").expect("gradle");
    assert!(describe(&other, "test").is_none());
}

#[test]
fn the_environment_the_managers_and_the_wrapper_are_searched() {
    let temp = tempfile::tempdir().expect("temp");
    let user = temp.path();
    let env_home = gradle(&user.join("tools/gradle"), "7.6.4");
    gradle(&user.join(".sdkman/candidates/gradle/8.10"), "8.10");
    gradle(&user.join(".asdf/installs/gradle/8.9"), "8.9");
    gradle(
        &user.join(".gradle/wrapper/dists/gradle-8.14.2-bin/2pb3mgt1p8/gradle-8.14.2"),
        "8.14.2",
    );
    gradle(&user.join(".devforge/toolchains/gradle/9.9.3"), "9.9.3");
    let mut places = places(user);
    places
        .env
        .insert("GRADLE_HOME".into(), env_home.display().to_string());
    assert_eq!(
        summary(&places),
        pairs(&[
            ("GRADLE_HOME", "7.6.4"),
            ("wrapper", "8.14.2"),
            ("sdkman", "8.10"),
            ("asdf", "8.9"),
            ("devforge", "9.9.3"),
        ])
    );
}

#[cfg(unix)]
#[test]
fn a_home_reached_twice_is_listed_once_under_the_first_place() {
    let temp = tempfile::tempdir().expect("temp");
    let user = temp.path();
    let home = gradle(&user.join(".sdkman/candidates/gradle/8.10"), "8.10");
    std::os::unix::fs::symlink(&home, user.join(".sdkman/candidates/gradle/current"))
        .expect("link");
    let mut places = places(user);
    places
        .env
        .insert("PATH".into(), home.join("bin").display().to_string());
    assert_eq!(summary(&places), pairs(&[("PATH", "8.10")]));
}

#[test]
fn homebrew_keeps_the_home_in_libexec() {
    let temp = tempfile::tempdir().expect("temp");
    let cellar = temp.path().join("Cellar/gradle");
    gradle(&cellar.join("9.3.1/libexec"), "9.3.1");
    let mut places = places(temp.path());
    places.system.push(("homebrew".into(), cellar));
    assert_eq!(summary(&places), pairs(&[("homebrew", "9.3.1")]));
}

#[test]
fn system_folders_count_only_when_named_for_gradle() {
    let temp = tempfile::tempdir().expect("temp");
    let opt = temp.path().join("opt");
    gradle(&opt.join("gradle-8.10"), "8.10");
    gradle(&opt.join("something-else"), "7.0");
    let mut places = places(temp.path());
    places.system.push(("system".into(), opt));
    assert_eq!(summary(&places), pairs(&[("system", "8.10")]));
}

#[test]
fn a_download_is_found_in_its_folder_or_its_one_subfolder() {
    let temp = tempfile::tempdir().expect("temp");
    let dir = temp.path().join("unpacked");
    gradle(&dir.join("gradle-8.10"), "8.10");
    let found = verify(&dir).expect("found");
    assert_eq!(found.version, "8.10");
    assert_eq!(found.home, dir.join("gradle-8.10"));

    gradle(&dir.join("gradle-8.9"), "8.9");
    assert_eq!(verify(&dir).expect_err("two").code(), "gradle.ambiguous");
    let empty = temp.path().join("empty");
    fs::create_dir_all(&empty).expect("empty");
    assert_eq!(verify(&empty).expect_err("none").code(), "gradle.not-found");
}
