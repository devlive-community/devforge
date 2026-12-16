use std::fs;
use std::path::PathBuf;

use super::{
    Problem, java_for, java_version, max_java, min_java, named_by_build, parse_java_home_list,
    with_versions, wrapper_version,
};

#[test]
fn gradle_versions_run_on_the_java_versions_of_its_matrix() {
    assert_eq!(max_java("9.3.1"), 25);
    assert_eq!(max_java("9.0.0"), 24);
    assert_eq!(max_java("8.14.2"), 24);
    assert_eq!(max_java("8.10"), 23);
    assert_eq!(max_java("8.7"), 21);
    assert_eq!(max_java("7.6.4"), 19);
    assert_eq!(max_java("4.10.3"), 8);
    assert_eq!(min_java("9.0-rc-1"), 17);
    assert_eq!(min_java("8.14"), 8);
}

/// A JDK folder of `java` in `dir`.
fn jdk(dir: &std::path::Path, java: u32) -> PathBuf {
    let home = dir.join(format!("jdk-{java}"));
    fs::create_dir_all(home.join("bin")).expect("bin");
    let exe = if cfg!(windows) { "java.exe" } else { "java" };
    fs::write(home.join("bin").join(exe), "").expect("java");
    fs::write(
        home.join("release"),
        format!("JAVA_VERSION=\"{java}.0.1\"\n"),
    )
    .expect("release");
    fs::canonicalize(home).expect("real")
}

#[test]
fn the_project_jdk_or_else_the_newest_gradle_runs_on_is_chosen() {
    let temp = tempfile::tempdir().expect("dir");
    let (j25, j21, j23, j11) = (
        jdk(temp.path(), 25),
        jdk(temp.path(), 21),
        jdk(temp.path(), 23),
        jdk(temp.path(), 11),
    );
    let jdks = with_versions(
        vec![j25.clone(), j21.clone()],
        vec![
            j23.clone(),
            j11.clone(),
            j21.clone(),
            temp.path().join("nothing"),
        ],
    );
    assert_eq!(jdks.len(), 4);
    let build = temp.path().join("build");
    fs::create_dir_all(&build).expect("build");
    let chosen = |gradle: &str, preferred: Option<&std::path::Path>| {
        java_for(&build, gradle, &jdks, preferred)
    };
    assert_eq!(chosen("9.3.1", None), Ok(Some(j25.clone())));
    assert_eq!(chosen("8.10", None), Ok(Some(j23.clone())));
    assert_eq!(chosen("8.7", None), Ok(Some(j21.clone())));
    // The project's JDK when Gradle runs on it.
    assert_eq!(chosen("9.3.1", Some(&j21)), Ok(Some(j21.clone())));
    assert_eq!(chosen("8.7", Some(&j25)), Ok(Some(j21.clone())));
    let old = with_versions(vec![j11.clone()], Vec::new());
    assert_eq!(
        java_for(&build, "9.3.1", &old, None),
        Err(Problem::NoJdk {
            gradle: "9.3.1".into(),
            min: 17,
            max: 25
        })
    );

    // A JDK the build names is taken as it is, when Gradle runs on it.
    let name = |home: &std::path::Path| {
        let written = home
            .display()
            .to_string()
            .replace('\\', "\\\\")
            .replace(':', "\\:");
        fs::write(
            build.join("gradle.properties"),
            format!("org.gradle.java.home = {written}\n"),
        )
        .expect("props");
    };
    name(&j21);
    assert_eq!(java_for(&build, "8.7", &old, None), Ok(None));
    assert_eq!(java_for(&build, "8.5", &old, None), Ok(None));
    name(&j25);
    assert!(matches!(
        java_for(&build, "8.7", &old, None),
        Err(Problem::NamedIncompatible {
            java: 25,
            min: 8,
            max: 21,
            ..
        })
    ));
    name(&temp.path().join("gone"));
    assert!(matches!(
        java_for(&build, "8.7", &old, None),
        Err(Problem::NamedMissing { .. })
    ));
}

#[test]
fn a_jdk_says_its_version_in_its_release_file() {
    let temp = tempfile::tempdir().expect("dir");
    let release = |text: &str| {
        fs::write(temp.path().join("release"), text).expect("release");
        java_version(temp.path())
    };
    assert_eq!(
        release("IMPLEMENTOR=\"x\"\nJAVA_VERSION=\"21.0.2\"\n"),
        Some(21)
    );
    assert_eq!(release("JAVA_VERSION=\"1.8.0_392\"\n"), Some(8));
    assert_eq!(release("JAVA_VERSION=\"25\"\n"), Some(25));
    assert_eq!(release("OTHER=1\n"), None);
}

#[test]
fn macos_lists_its_jdks_with_their_folders() {
    let text = "Matching Java Virtual Machines (2):\n    25.0.4 (arm64) \"Oracle Corporation\" - \"Oracle GraalVM 25.0.4+7.1\" /Library/Java/JavaVirtualMachines/graalvm-25.jdk/Contents/Home\n    21.0.8 (arm64) \"Microsoft\" - \"OpenJDK 21.0.8\" /Users/me/Library/Java/ms-21/Contents/Home\n/Library/Java/JavaVirtualMachines/graalvm-25.jdk/Contents/Home\n";
    assert_eq!(
        parse_java_home_list(text),
        [
            PathBuf::from("/Library/Java/JavaVirtualMachines/graalvm-25.jdk/Contents/Home"),
            PathBuf::from("/Users/me/Library/Java/ms-21/Contents/Home"),
        ]
    );
}

#[test]
fn a_build_may_name_its_jdk_and_its_gradle() {
    let temp = tempfile::tempdir().expect("dir");
    let root = temp.path();
    assert_eq!(named_by_build(root), None);
    fs::write(
        root.join("gradle.properties"),
        "org.gradle.jvmargs=-Xmx2g\n",
    )
    .expect("props");
    assert_eq!(named_by_build(root), None);
    fs::write(
        root.join("gradle.properties"),
        "org.gradle.java.home=C\\:\\\\jdk\n",
    )
    .expect("props");
    assert_eq!(named_by_build(root).as_deref(), Some("C:\\jdk"));

    assert_eq!(wrapper_version(root), None);
    fs::create_dir_all(root.join("gradle/wrapper")).expect("dir");
    fs::write(
        root.join("gradle/wrapper/gradle-wrapper.properties"),
        "distributionUrl=https\\://services.gradle.org/distributions/gradle-8.14.2-bin.zip\n",
    )
    .expect("wrapper");
    assert_eq!(wrapper_version(root).as_deref(), Some("8.14.2"));
}
