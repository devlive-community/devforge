use std::fs;
use std::path::Path;

use devforge_base::Error;
use serde_json::json;

use super::{classpath, failure, fingerprint, load, log_line, request, save};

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

#[test]
fn gradle_s_output_while_importing_becomes_the_task_s_log() {
    let note = |from: &str, key: &str, method: &str, line: serde_json::Value| json!({ "from": from, "data": { "key": key, "method": method, "data": line } });
    let key = "gradle-import:/p/shop";
    assert_eq!(
        log_line(&note(
            super::BRIDGE,
            key,
            "$/log",
            json!({ "level": "warn", "text": "> Task :compileJava" })
        )),
        Some((
            key.to_string(),
            "warn".to_string(),
            "> Task :compileJava".to_string()
        ))
    );
    assert_eq!(
        log_line(&note(
            super::BRIDGE,
            key,
            "$/log",
            json!({ "level": "loud", "text": "x" })
        ))
        .map(|l| l.1),
        Some("info".to_string()),
        "an unknown level reads as info"
    );
    for other in [
        note("org.example.other", key, "$/log", json!({ "text": "x" })),
        note(
            super::BRIDGE,
            "maven-import:/p",
            "$/log",
            json!({ "text": "x" }),
        ),
        note(super::BRIDGE, key, "$/progress", json!({ "step": 1 })),
        note(super::BRIDGE, key, "$/log", json!({ "level": "info" })),
    ] {
        assert_eq!(log_line(&other), None, "{other}");
    }
}
