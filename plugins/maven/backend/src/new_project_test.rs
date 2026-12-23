use super::*;

fn project(directory: &Path, group: &str, java: &str, sample: bool) -> NewProject {
    NewProject {
        directory: directory.to_path_buf(),
        name: "My Shop".into(),
        options: Options {
            group_id: group.into(),
            java_version: java.into(),
            sample,
        },
    }
}

#[test]
fn a_project_has_a_program_and_a_test_in_its_package() {
    let temp = tempfile::tempdir().expect("temp");
    generate(&project(temp.path(), "com.acme", "17", true)).expect("made");
    let read = |path: &str| std::fs::read_to_string(temp.path().join(path)).expect(path);
    let pom = read("pom.xml");
    assert!(pom.contains("<artifactId>my-shop</artifactId>"));
    assert!(pom.contains("<maven.compiler.release>17</maven.compiler.release>"));
    assert!(pom.contains("junit-jupiter"));
    assert!(read("src/main/java/com/acme/Main.java").starts_with("package com.acme;"));
    assert!(read("src/test/java/com/acme/MainTest.java").contains("@Test"));
    assert!(read(".gitignore").contains("target/"));
}

#[test]
fn an_empty_project_has_its_folders_only() {
    let temp = tempfile::tempdir().expect("temp");
    generate(&project(temp.path(), "com.acme", "8", false)).expect("made");
    let pom = std::fs::read_to_string(temp.path().join("pom.xml")).expect("pom");
    assert!(!pom.contains("junit"));
    assert!(pom.contains("<maven.compiler.source>8</maven.compiler.source>"));
    let sources = temp.path().join("src/main/java");
    assert_eq!(std::fs::read_dir(sources).expect("sources").count(), 0);
}

#[test]
fn a_group_that_is_no_package_is_refused_before_anything_is_written() {
    let temp = tempfile::tempdir().expect("temp");
    for group in ["", "com..acme", "com.new", "1st", "a-b", "../up"] {
        let error = generate(&project(temp.path(), group, "21", true)).expect_err(group);
        assert_eq!(error.code(), "maven.group-invalid", "{group}");
    }
    assert_eq!(std::fs::read_dir(temp.path()).expect("folder").count(), 0);
}

#[test]
fn artifacts_are_named_as_maven_allows() {
    assert_eq!(artifact("My  Shop!"), "my-shop");
    assert_eq!(artifact("演示"), "app");
    assert_eq!(artifact("api_v2.1"), "api_v2.1");
}
