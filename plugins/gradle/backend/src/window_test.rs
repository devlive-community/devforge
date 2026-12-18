use std::path::{Path, PathBuf};

use serde_json::json;

use super::*;

#[test]
fn tasks_are_grouped_by_name_with_the_ungrouped_last() {
    let tasks = vec![
        json!({ "name": "jar", "path": ":app:jar", "group": "build" }),
        json!({ "name": "assemble", "path": ":app:assemble", "group": "Build" }),
        json!({ "name": "prepareKotlin", "path": ":app:prepareKotlin" }),
        json!({ "name": "test", "path": ":app:test", "group": "verification", "description": "Runs the tests." }),
        json!({ "name": "", "path": ":app:" }),
    ];
    let groups = task_groups(&tasks);
    let names: Vec<&str> = groups
        .iter()
        .map(|g| g["group"].as_str().expect("group"))
        .collect();
    assert_eq!(names, ["build", "verification", OTHER]);
    assert_eq!(groups[0]["tasks"][0]["name"], "assemble");
    assert_eq!(groups[0]["tasks"][1]["path"], ":app:jar");
    assert_eq!(groups[1]["tasks"][0]["description"], "Runs the tests.");
    assert_eq!(
        groups[2]["tasks"][0]["description"],
        serde_json::Value::Null
    );
}

#[test]
fn a_build_lists_its_root_project_first_with_tasks_and_dependencies() {
    let answer = json!({
        "gradleVersion": "8.14.2",
        "modules": [
            {
                "name": "app", "path": ":app", "dir": "/w/app",
                "tasks": [{ "name": "run", "path": ":app:run", "group": "application" }],
                "dependencies": [
                    { "kind": "module", "name": "lib", "scope": "COMPILE" },
                    { "kind": "library", "group": "org.junit", "artifact": "junit", "version": "5", "scope": "TEST" },
                    { "kind": "library", "group": "a", "artifact": "b", "version": "1", "scope": "PROVIDED" },
                    { "kind": "library", "group": "a", "artifact": "b", "version": "1", "scope": "RUNTIME" },
                    { "kind": "library", "file": "/w/libs/local.jar", "scope": "COMPILE" },
                ],
            },
            { "name": "w", "path": ":", "dir": "/w", "dependencies": [] },
        ],
    });
    let shown = build(Path::new("/w"), Some(&answer));
    assert_eq!(shown["name"], "w");
    assert_eq!(shown["resolved"], true);
    assert_eq!(shown["gradleVersion"], "8.14.2");
    assert_eq!(shown["modules"][0]["path"], ":");
    // Gradle said nothing of its tasks: an older answer.
    assert_eq!(shown["modules"][0]["tasks"], serde_json::Value::Null);
    let app = &shown["modules"][1];
    assert_eq!(app["tasks"][0]["group"], "application");
    let deps = app["dependencies"].as_array().expect("dependencies");
    assert_eq!(
        deps[0],
        json!({ "kind": "project", "name": "lib", "scope": "compile" })
    );
    assert_eq!(deps[1]["name"], "a:b");
    assert_eq!(deps[1]["scope"], "compile");
    assert_eq!(deps[2]["name"], "local.jar");
    assert_eq!(deps[3]["name"], "org.junit:junit");
    assert_eq!(deps[3]["scope"], "test");
}

#[test]
fn a_build_gradle_has_not_answered_for_has_no_projects() {
    let shown = build(Path::new("/w/sub"), None);
    assert_eq!(shown["resolved"], false);
    assert_eq!(shown["modules"], json!([]));
}

#[test]
fn the_view_has_the_builds_and_the_choices() {
    let builds = vec![(PathBuf::from("/w/a"), None), (PathBuf::from("/w/b"), None)];
    let options = Options { offline: true };
    let shown = view(Path::new("/w"), &builds, &options, true);
    assert_eq!(shown["builds"].as_array().map(Vec::len), Some(2));
    assert_eq!(shown["offline"], true);
    assert_eq!(shown["importing"], true);
}

#[test]
fn choices_are_kept_by_project() {
    let data = tempfile::tempdir().expect("temp");
    let root = Path::new("/w");
    assert_eq!(load_options(data.path(), root), Options::default());
    save_options(data.path(), root, &Options { offline: true }).expect("saved");
    assert!(load_options(data.path(), root).offline);
    assert!(!load_options(data.path(), Path::new("/other")).offline);
    assert_ne!(
        Options { offline: true }.fingerprint(),
        Options::default().fingerprint()
    );
}
