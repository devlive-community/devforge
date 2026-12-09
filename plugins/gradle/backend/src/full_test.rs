use std::fs;
use std::path::Path;

use devforge_base::Error;
use serde_json::json;

use super::{classpath, failure, fingerprint, load, request, save};

#[test]
fn the_fingerprint_follows_the_build_files_and_what_runs_them() {
    let temp = tempfile::tempdir().expect("dir");
    let file = temp.path().join("build.gradle");
    fs::write(&file, "a").expect("write");
    let files = vec![file.clone()];
    let first = fingerprint(&files, "gradle 9|jdk 25");
    assert_eq!(first, fingerprint(&files, "gradle 9|jdk 25"));
    assert_ne!(first, fingerprint(&files, "gradle 9|jdk 21"));
    fs::write(&file, "b").expect("write");
    assert_ne!(first, fingerprint(&files, "gradle 9|jdk 25"));
}

#[test]
fn answers_are_kept_per_build() {
    let temp = tempfile::tempdir().expect("dir");
    let data = temp.path().join("data");
    let (root, other) = (Path::new("/p/shop"), Path::new("/p/other"));
    assert_eq!(load(&data, root), None);
    save(&data, root, "f1", &json!({ "modules": [] })).expect("save");
    assert_eq!(
        load(&data, root),
        Some(("f1".to_string(), json!({ "modules": [] })))
    );
    assert_eq!(load(&data, other), None);
}

#[test]
fn the_java_code_runs_on_the_package_jars_with_the_build_s_gradle_and_jdk() {
    let temp = tempfile::tempdir().expect("dir");
    fs::create_dir_all(temp.path().join("lib")).expect("lib");
    for name in [
        "gradle-tooling-api-9.9.3.jar",
        "gradle-bridge.jar",
        "notes.txt",
    ] {
        fs::write(temp.path().join("lib").join(name), "").expect("jar");
    }
    assert_eq!(
        classpath(temp.path()),
        ["lib/gradle-bridge.jar", "lib/gradle-tooling-api-9.9.3.jar"]
    );
    assert_eq!(
        request(Path::new("/p"), None, None),
        json!({ "project": "/p" })
    );
    assert_eq!(
        request(
            Path::new("/p"),
            Some(Path::new("/g")),
            Some(Path::new("/j"))
        ),
        json!({ "project": "/p", "gradleHome": "/g", "javaHome": "/j" })
    );
}

#[test]
fn failures_outside_the_plugin_read_as_a_failed_import() {
    assert_eq!(
        failure(Error::new("gradle.import-failed")).code(),
        "gradle.import-failed"
    );
    assert_eq!(
        failure(Error::new("task.cancelled")).code(),
        "task.cancelled"
    );
    let wrapped = failure(Error::new("bridge.classpath-invalid"));
    assert_eq!(wrapped.code(), "gradle.import-failed");
}
