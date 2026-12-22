use std::fs;
use std::path::{Path, PathBuf};

use super::{feature_of, find_in, inspect};
use crate::runtime::JAVA;

const JAVAC: &str = if cfg!(windows) { "javac.exe" } else { "javac" };

/// A JDK at `home` with these `release` lines.
fn runtime(home: &Path, release: &str) {
    fs::create_dir_all(home.join("bin")).expect("bin");
    fs::write(home.join("bin").join(JAVA), "").expect("java");
    fs::write(home.join("bin").join(JAVAC), "").expect("javac");
    fs::write(home.join("release"), release).expect("release");
}

#[test]
fn versions_name_their_java_version() {
    assert_eq!(feature_of("25.0.4"), Some(25));
    assert_eq!(feature_of("26-ea"), Some(26));
    assert_eq!(feature_of("1.8.0_202"), Some(8));
    assert_eq!(feature_of("x"), None);
}

#[test]
fn a_runtime_is_known_by_its_release_file() {
    let temp = tempfile::tempdir().expect("temp");
    let graal = temp.path().join("graalvm-25.jdk");
    runtime(
        &graal.join("Contents/Home"),
        "IMPLEMENTOR=\"Oracle Corporation\"\nJAVA_VERSION=\"25.0.4\"\nGRAALVM_VERSION=\"25.0.4\"\n",
    );
    let found = inspect(&graal).expect("a macOS bundle");
    assert_eq!(found.home, graal.join("Contents/Home"));
    assert_eq!(found.label(), "GraalVM 25");
    assert_eq!(found.version, "25.0.4");
    let as_runtime = found.runtime();
    assert_eq!(as_runtime.name, "GraalVM 25");
    assert_eq!(as_runtime.java, graal.join("Contents/Home/bin").join(JAVA));

    let temurin = temp.path().join("temurin");
    runtime(
        &temurin,
        "IMPLEMENTOR=\"Eclipse Adoptium\"\nJAVA_VERSION=\"26\"\n",
    );
    assert_eq!(
        inspect(&temurin).expect("plain").label(),
        "Eclipse Adoptium 26"
    );

    let old = temp.path().join("old");
    runtime(&old, "JAVA_VERSION=\"21.0.8\"\n");
    assert_eq!(inspect(&old), None, "too old");
    let jre = temp.path().join("jre");
    runtime(
        &jre,
        "JAVA_VERSION=\"25.0.5\"\nMODULES=\"java.base jdk.jdi\"\n",
    );
    fs::remove_file(jre.join("bin").join(JAVAC)).expect("javac");
    assert_eq!(inspect(&jre), None, "a JRE, whatever its release file says");
    let launcherless = temp.path().join("launcherless");
    fs::create_dir_all(&launcherless).expect("dir");
    fs::write(launcherless.join("release"), "JAVA_VERSION=\"25\"\n").expect("release");
    assert_eq!(inspect(&launcherless), None, "no java");
    assert_eq!(inspect(&temp.path().join("missing")), None);
}

#[test]
fn the_newest_comes_first_and_each_home_once() {
    let temp = tempfile::tempdir().expect("temp");
    let parent = temp.path().join("jvms");
    runtime(&parent.join("a"), "JAVA_VERSION=\"25.0.4\"\n");
    runtime(&parent.join("b"), "JAVA_VERSION=\"25.0.10\"\n");
    runtime(&parent.join("c"), "JAVA_VERSION=\"26\"\n");
    runtime(&parent.join("d"), "JAVA_VERSION=\"17\"\n");
    let homes: Vec<PathBuf> = vec![parent.join("a")];
    let found = find_in(&homes, &[parent.clone(), temp.path().join("none")]);
    let versions: Vec<&str> = found.iter().map(|j| j.version.as_str()).collect();
    assert_eq!(versions, ["26", "25.0.10", "25.0.4"]);
    assert_eq!(found[0].product, "Java");
}
