use std::fs;
use std::path::Path;

use serde_json::{Value, json};

use devforge_process_sdk::roots::Nested;

use super::{build_files, build_roots, fallback, file_url, is_build, merge, merge_models, model};

fn dir(path: &Path) {
    fs::create_dir_all(path).expect("dir");
}

/// What Gradle answers for a root with `core` and `app` (`app` uses `core`).
fn answer(root: &Path) -> Value {
    let p = |rest: &str| root.join(rest).display().to_string();
    for folder in [
        "core/src/main/java",
        "core/src/test/java",
        "app/src/main/java",
    ] {
        dir(&root.join(folder));
    }
    let guava = |scope: &str| {
        json!({
            "scope": scope, "kind": "library", "file": "/g/guava-33.jar", "source": "/g/guava-33-sources.jar",
            "javadoc": null, "group": "com.google.guava", "artifact": "guava", "version": "33.0.0-jre",
        })
    };
    json!({
        "gradleVersion": "9.3.1",
        "languageLevel": "17",
        "modules": [
            {
                "name": "sample", "path": ":", "dir": p(""), "buildDir": p("build"),
                "contentRoots": [{ "path": p(""), "sourceRoots": [], "excluded": [p("build")] }],
                "dependencies": [],
            },
            {
                "name": "app", "path": ":app", "dir": p("app"), "buildDir": p("app/build"),
                "contentRoots": [{ "path": p("app"), "sourceRoots": [
                    { "path": p("app/src/main/java"), "kind": "main" },
                    { "path": p("app/src/test/java"), "kind": "test" },
                ], "excluded": [] }],
                "dependencies": [
                    { "scope": "COMPILE", "kind": "module", "name": "core" },
                    guava("RUNTIME"),
                    guava("TEST"),
                ],
            },
            {
                "name": "core", "path": ":core", "dir": p("core"), "buildDir": p("core/out"), "languageLevel": "21",
                "contentRoots": [{ "path": p("core"), "sourceRoots": [
                    { "path": p("core/src/main/java"), "kind": "main" },
                    { "path": p("core/src/test/java"), "kind": "test" },
                ], "excluded": [] }],
                "dependencies": [
                    guava("COMPILE"),
                    guava("TEST"),
                    { "scope": "PROVIDED", "kind": "library", "file": "/l/lombok.jar", "group": "org.projectlombok", "artifact": "lombok", "version": "1.18.30" },
                    { "scope": "PROVIDED", "kind": "library", "file": "/x/local.jar" },
                    { "scope": "RUNTIME", "kind": "library", "file": "/x/local.jar" },
                    { "scope": "TEST", "kind": "library", "file": "/j/junit.jar", "group": "org.junit.jupiter", "artifact": "junit-jupiter", "version": "5.10.2" },
                ],
            },
        ],
    })
}

#[test]
fn scopes_merge_into_the_widest() {
    assert_eq!(merge(None, "TEST"), "test");
    assert_eq!(merge(Some("test"), "RUNTIME"), "runtime");
    assert_eq!(merge(Some("runtime"), "TEST"), "runtime");
    assert_eq!(merge(Some("compile"), "TEST"), "compile");
    assert_eq!(merge(Some("provided"), "RUNTIME"), "compile");
    assert_eq!(merge(Some("runtime"), "PROVIDED"), "compile");
    assert_eq!(merge(Some("provided"), "TEST"), "provided");
}

#[test]
fn every_gradle_project_becomes_a_module() {
    let temp = tempfile::tempdir().expect("dir");
    let root = temp.path();
    let model = model(&answer(root));
    let modules = model["modules"].as_array().expect("modules");
    let names: Vec<&str> = modules.iter().filter_map(|m| m["name"].as_str()).collect();
    assert_eq!(names, ["sample", "app", "core"]);
    assert_eq!(modules[0]["kind"], "gradle-aggregator");
    assert!(modules[0]["properties"]["java"]["output"].is_null());

    let app = &modules[1];
    assert_eq!(app["kind"], "java");
    assert_eq!(
        app["contentRoots"][0]["sourceRoots"],
        json!([{ "path": file_url(&root.join("app/src/main/java")), "kind": "main" }]),
        "folders that are not there are left out"
    );
    assert_eq!(
        app["dependencies"],
        json!([
            { "target": { "kind": "sdk" }, "scope": "compile" },
            { "target": { "kind": "module", "name": "core" }, "scope": "compile" },
            { "target": { "kind": "library", "name": "com.google.guava:guava:33.0.0-jre" }, "scope": "runtime" },
        ])
    );
    assert_eq!(app["properties"]["java"]["languageLevel"], "17");
    assert_eq!(app["properties"]["gradle"]["path"], ":app");
    assert_eq!(
        app["properties"]["java"]["output"],
        json!(file_url(&root.join("app/build/classes/java/main")))
    );
    assert_eq!(
        app["properties"]["java"]["kotlinOutput"],
        json!(file_url(&root.join("app/build/classes/kotlin/main")))
    );
    assert_eq!(
        app["properties"]["java"]["testResourceOutput"],
        json!(file_url(&root.join("app/build/resources/test")))
    );

    let core = &modules[2];
    assert_eq!(
        core["properties"]["java"]["languageLevel"], "21",
        "its own level"
    );
    assert_eq!(
        core["properties"]["java"]["testOutput"],
        json!(file_url(&root.join("core/out/classes/java/test"))),
        "below its own build folder"
    );
    let scopes: Vec<(String, String)> = core["dependencies"]
        .as_array()
        .expect("dependencies")
        .iter()
        .skip(1)
        .map(|d| {
            (
                d["target"]["name"].as_str().unwrap_or_default().to_string(),
                d["scope"].as_str().unwrap_or_default().to_string(),
            )
        })
        .collect();
    assert_eq!(
        scopes,
        [
            (
                "com.google.guava:guava:33.0.0-jre".to_string(),
                "compile".to_string()
            ),
            (
                "org.projectlombok:lombok:1.18.30".to_string(),
                "provided".to_string()
            ),
            ("local.jar".to_string(), "compile".to_string()),
            (
                "org.junit.jupiter:junit-jupiter:5.10.2".to_string(),
                "test".to_string()
            ),
        ]
    );

    let libraries = model["libraries"].as_array().expect("libraries");
    assert_eq!(libraries.len(), 4, "each once");
    let guava = libraries
        .iter()
        .find(|l| l["name"] == "com.google.guava:guava:33.0.0-jre")
        .expect("guava");
    assert_eq!(
        guava,
        &json!({
            "name": "com.google.guava:guava:33.0.0-jre",
            "classes": ["file:///g/guava-33.jar"],
            "sources": ["file:///g/guava-33-sources.jar"],
            "coordinates": "com.google.guava:guava:33.0.0-jre",
        })
    );
    let local = libraries
        .iter()
        .find(|l| l["name"] == "local.jar")
        .expect("local");
    assert!(local["coordinates"].is_null());
}

#[test]
fn before_gradle_answers_the_build_is_one_module() {
    let temp = tempfile::tempdir().expect("dir");
    let root = temp.path().join("shop");
    dir(&root.join("src/main/java"));
    let model = fallback(&root);
    let module = &model["modules"][0];
    assert_eq!(module["name"], "shop");
    assert_eq!(module["kind"], "java");
    assert_eq!(
        module["contentRoots"][0]["sourceRoots"],
        json!([{ "path": file_url(&root.join("src/main/java")), "kind": "main" }])
    );
    let empty = temp.path().join("empty");
    dir(&empty);
    assert_eq!(fallback(&empty)["modules"][0]["kind"], "gradle-aggregator");
}

#[test]
fn the_build_files_are_found_outside_output_folders() {
    let temp = tempfile::tempdir().expect("dir");
    let root = temp.path();
    for file in [
        "settings.gradle.kts",
        "build.gradle.kts",
        "gradle.properties",
        "gradle/libs.versions.toml",
        "gradle/wrapper/gradle-wrapper.properties",
        "core/build.gradle",
        "core/build/tmp/build.gradle",
        ".gradle/x/build.gradle",
        "core/src/main/resources/build.gradle",
        "other.versions.toml",
    ] {
        let path = root.join(file);
        dir(path.parent().expect("parent"));
        fs::write(&path, "x").expect("write");
    }
    let files = build_files(root);
    let found: Vec<&Path> = files
        .iter()
        .map(|p| p.strip_prefix(root).expect("inside"))
        .collect();
    assert_eq!(
        found,
        [
            "build.gradle.kts",
            "core/build.gradle",
            "gradle/libs.versions.toml",
            "gradle/wrapper/gradle-wrapper.properties",
            "gradle.properties",
            "settings.gradle.kts",
        ]
        .map(Path::new)
    );
    assert!(is_build(root));
    assert!(!is_build(&root.join("gradle")));
}

#[test]
fn builds_below_a_project_that_is_none_are_found_and_merged() {
    let temp = tempfile::tempdir().expect("temp");
    let root = temp.path();
    fs::create_dir_all(root.join("server/app")).expect("dirs");
    fs::write(root.join("server/settings.gradle.kts"), "").expect("write");
    fs::write(root.join("server/app/build.gradle.kts"), "").expect("write");
    fs::create_dir_all(root.join("tools/cli")).expect("dirs");
    fs::write(root.join("tools/cli/build.gradle"), "").expect("write");
    assert_eq!(
        build_roots(root, Nested::default()),
        [root.join("server"), root.join("tools/cli")],
        "a subproject belongs to the build holding it"
    );
    let off = Nested {
        enabled: false,
        depth: None,
    };
    assert!(build_roots(root, off).is_empty());

    let library = json!({ "name": "org:lib:1" });
    let merged = merge_models(&[
        json!({ "modules": [{ "name": "app" }], "libraries": [library] }),
        json!({ "modules": [{ "name": "cli" }], "libraries": [library] }),
    ]);
    assert_eq!(
        merged,
        json!({ "modules": [{ "name": "app" }, { "name": "cli" }], "libraries": [library] })
    );
    assert_eq!(merge_models(&[]), json!({ "modules": [], "libraries": [] }));
}
