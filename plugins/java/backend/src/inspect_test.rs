use std::path::Path;

use serde_json::json;

use super::inspect;

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().expect("parent")).expect("dir");
    std::fs::write(path, text).expect("write");
}

#[test]
fn the_problems_of_every_java_file_of_the_folder_are_reported_in_order() {
    let dir = tempfile::tempdir().expect("dir");
    let root = dir.path();
    write(
        &root.join("src/p/A.java"),
        "package p;\nclass A {\n    void go() { int unused = 1; }\n}\n",
    );
    write(
        &root.join("src/p/B.java"),
        "package p;\nclass B {\n    int x\n}\n",
    );
    write(
        &root.join("target/p/C.java"),
        "package p;\nclass C { int y }\n",
    );
    // No JDK: only what needs none is reported.
    let none = root.join("no-jdk");
    let answer = inspect(json!({ "project": root, "jdk": none })).expect("inspect");
    let problems = answer["problems"].as_array().expect("problems");
    let found: Vec<(String, &str)> = problems
        .iter()
        .map(|p| {
            let path = p["path"].as_str().expect("path");
            let name = Path::new(path).file_name().expect("name");
            (
                name.to_string_lossy().to_string(),
                p["key"].as_str().expect("key"),
            )
        })
        .collect();
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!(found[0], ("A.java".to_string(), "java.unused.variable"));
    assert_eq!(found[1].0, "B.java");
    assert_eq!(problems[0]["severity"], "warning");
    assert_eq!(problems[0]["params"]["name"], "unused");

    // Only what is asked about.
    let answer =
        inspect(json!({ "project": root, "jdk": none, "paths": [root.join("src/p/B.java")] }))
            .expect("inspect");
    assert_eq!(answer["problems"].as_array().expect("problems").len(), 1);
}
