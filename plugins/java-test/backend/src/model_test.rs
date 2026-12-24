use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::{jar_version, line_of, local, locate, module_of, source_file, test_classpath};

fn url(path: &Path) -> String {
    format!("file://{}", path.display())
}

/// Two java modules: `app` depends on `core`; each has main and test sources and outputs.
fn project(root: &Path) -> Value {
    for dir in [
        "core/src/main/java/a",
        "core/src/test/java/a",
        "core/target/classes",
        "app/src/test/java/b/c",
        "app/target/classes",
        "app/target/test-classes",
    ] {
        fs::create_dir_all(root.join(dir)).expect("dir");
    }
    fs::write(
        root.join("app/src/test/java/b/c/OrderTest.java"),
        "package b.c;\n",
    )
    .expect("source");
    let module = |name: &str, deps: Value| {
        json!({
            "kind": "java",
            "contentRoots": [{ "sourceRoots": [
                { "kind": "main", "path": url(&root.join(name).join("src/main/java")) },
                { "kind": "test", "path": url(&root.join(name).join("src/test/java")) },
            ]}],
            "dependencies": deps,
            "properties": { "java": {
                "output": url(&root.join(name).join("target/classes")),
                "testOutput": url(&root.join(name).join("target/test-classes")),
            }},
        })
    };
    json!({
        "modules": {
            "core": module("core", json!([
                { "scope": "compile", "target": { "kind": "library", "name": "guava" } },
                { "scope": "test", "target": { "kind": "library", "name": "junit" } },
            ])),
            "app": module("app", json!([
                { "scope": "compile", "target": { "kind": "module", "name": "core" } },
                { "scope": "test", "target": { "kind": "library", "name": "junit" } },
            ])),
            "docs": { "kind": "other" },
        },
        "libraries": {
            "guava": { "classes": ["file:///m2/guava-33.jar"] },
            "junit": { "classes": ["file:///m2/junit-platform-engine-1.10.2.jar", "file:///m2/junit-jupiter-api-5.10.2.jar"] },
        },
    })
}

#[test]
fn model_paths_are_file_urls() {
    assert_eq!(local("file:///a/b"), Some(PathBuf::from("/a/b")));
    assert_eq!(local("/a/b"), None);
}

#[test]
fn the_module_is_named_or_holds_the_class_or_package() {
    let dir = tempfile::tempdir().expect("dir");
    let model = project(dir.path());
    assert_eq!(module_of(&model, " core ", "", "").expect("named"), "core");
    assert_eq!(
        module_of(&model, "nope", "", "")
            .expect_err("unknown")
            .code(),
        "java-test.module-unknown"
    );
    assert_eq!(
        module_of(&model, "", "b.c.OrderTest", "").expect("class"),
        "app"
    );
    assert_eq!(
        module_of(&model, "", "x.Missing", "")
            .expect_err("missing")
            .code(),
        "java-test.class-not-found"
    );
    assert_eq!(module_of(&model, "", "", "b.c").expect("package"), "app");
    assert_eq!(
        module_of(&model, "", "", "")
            .expect_err("two modules")
            .code(),
        "java-test.module-needed"
    );
}

#[test]
fn tests_run_on_their_classes_then_the_modules_and_libraries_they_use() {
    let dir = tempfile::tempdir().expect("dir");
    let root = dir.path();
    let model = project(root);
    let classpath = test_classpath(&model, "app").expect("classpath");
    assert_eq!(
        classpath,
        [
            root.join("app/target/test-classes"),
            root.join("app/target/classes"),
            PathBuf::from("/m2/junit-platform-engine-1.10.2.jar"),
            PathBuf::from("/m2/junit-jupiter-api-5.10.2.jar"),
            root.join("core/target/classes"),
            PathBuf::from("/m2/guava-33.jar"),
        ],
        "core's own test libraries stay out"
    );
    // Gradle's Kotlin plugin has folders of its own; without Java code only those are there.
    let mut kotlin = model.clone();
    let java = &mut kotlin["modules"]["app"]["properties"]["java"];
    java["testOutput"] = json!(url(&root.join("app/target/none")));
    for (key, name) in [
        ("testKotlinOutput", "kotlin-test"),
        ("kotlinOutput", "kotlin"),
        ("resourceOutput", "resources"),
    ] {
        let dir = root.join("app/target").join(name);
        std::fs::create_dir_all(&dir).expect("folder");
        java[key] = json!(url(&dir));
    }
    let classpath = test_classpath(&kotlin, "app").expect("classpath");
    assert_eq!(
        classpath[..4],
        ["kotlin-test", "classes", "kotlin", "resources"]
            .map(|name| root.join("app/target").join(name))
    );
    let unbuilt = test_classpath(&model, "core").expect_err("not built");
    assert_eq!(unbuilt.code(), "java-test.not-built");
}

#[test]
fn a_source_file_is_found_by_its_outer_class() {
    let dir = tempfile::tempdir().expect("dir");
    let model = project(dir.path());
    let roots = vec![dir.path().join("app/src/test/java")];
    let file = dir.path().join("app/src/test/java/b/c/OrderTest.java");
    assert_eq!(
        source_file(&roots, "b.c.OrderTest$Nested"),
        Some(file.clone())
    );
    assert_eq!(source_file(&roots, "b.c.Other"), None);
    fs::write(
        &file,
        "package b.c;\n\nclass OrderTest {\n  @Test\n  void totals() {}\n\n  @Nested\n  class Nested {\n    @Test void totals() {}\n  }\n}\n",
    )
    .expect("write");
    let at = |location: Value| locate(&model, &location).expect("found");
    assert_eq!(
        at(json!({ "class": "b.c.OrderTest" })),
        (file.clone(), Some(3))
    );
    assert_eq!(
        at(json!({ "class": "b.c.OrderTest", "method": "totals" })),
        (file.clone(), Some(5))
    );
    assert_eq!(
        at(json!({ "class": "b.c.OrderTest$Nested", "method": "totals" })),
        (file.clone(), Some(9))
    );
    assert_eq!(
        at(json!({ "class": "b.c.OrderTest", "method": "gone" })),
        (file, Some(3))
    );
    assert_eq!(locate(&model, &json!({ "class": "x.Y" })), None);
}

#[test]
fn declarations_are_whole_words() {
    let text = "class FooTest {\n  void totalsAll() {}\n  void totals () {}\n}\n";
    assert_eq!(line_of(text, "totals", true, None), Some(3));
    assert_eq!(line_of(text, "Foo", false, None), None);
    assert_eq!(line_of(text, "FooTest", false, None), Some(1));
}

#[test]
fn jar_versions_come_from_their_names() {
    let jar = |name: &str| PathBuf::from("/r").join(name);
    assert_eq!(
        jar_version(
            &jar("junit-platform-engine-1.10.2.jar"),
            "junit-platform-engine"
        )
        .as_deref(),
        Some("1.10.2")
    );
    assert_eq!(
        jar_version(
            &jar("junit-platform-engine-6.0.1.jar"),
            "junit-platform-engine"
        )
        .as_deref(),
        Some("6.0.1")
    );
    assert_eq!(
        jar_version(
            &jar("junit-platform-engine-tests-1.jar"),
            "junit-platform-engine"
        ),
        None
    );
    assert_eq!(
        jar_version(
            &jar("junit-platform-launcher-1.10.2.jar"),
            "junit-platform-engine"
        ),
        None
    );
}
