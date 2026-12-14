use std::path::{Path, PathBuf};

use super::{Options, classes, java_files, run};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/src")
}

#[test]
fn java_files_are_found_in_folders_once() {
    let dir = fixtures();
    let file = dir.join("demo/Shapes.java");
    let found = java_files(&[dir.clone(), file.clone()]).expect("files");
    assert_eq!(found, [std::fs::canonicalize(&file).expect("canonical")]);
    assert!(java_files(&[dir.join("missing")]).is_err());
}

#[test]
fn a_jdk_s_version_comes_from_its_release_file() {
    let dir = tempfile::tempdir().expect("dir");
    std::fs::write(dir.path().join("release"), "JAVA_VERSION=\"21.0.2\"\n").expect("write");
    assert_eq!(classes::jdk_version(dir.path()), Some(21));
    std::fs::write(dir.path().join("release"), "JAVA_VERSION=\"1.8.0_402\"\n").expect("write");
    assert_eq!(classes::jdk_version(dir.path()), Some(8));
    assert_eq!(classes::jdk_version(&dir.path().join("none")), None);
}

/// The fixtures use what DevForge already answers: it must agree with javac on every fact.
/// Needs a JDK 21 or later (skipped without one).
#[test]
fn devforge_agrees_with_javac_on_the_fixtures() {
    let Some(jdk) = classes::default_jdk().filter(|home| {
        classes::jdk_version(home).is_some_and(|v| v >= 21) && home.join("lib/modules").is_file()
    }) else {
        eprintln!("skipped: no JDK 21 or later");
        return;
    };
    let options = Options {
        jdk,
        classpath: Vec::new(),
        inputs: vec![fixtures()],
    };
    let outcome = run(&options).expect("compared");
    assert_eq!(outcome.javac_errors, 0, "{}", outcome.javac_log);
    let total = outcome.report.total();
    assert!(total.agree > 100, "compared too little: {total:?}");
    assert!(
        outcome.report.differences.is_empty(),
        "{}",
        outcome.report.render(&outcome.texts, "", 100)
    );
}
