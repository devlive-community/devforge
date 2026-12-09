use std::path::{Path, PathBuf};

use serde_json::json;

use super::{Model, local};

fn project() -> serde_json::Value {
    json!({
        "modules": {
            "app": {
                "name": "app", "kind": "java",
                "contentRoots": [{ "path": "file:///p/app", "sourceRoots": [
                    { "path": "file:///p/app/src/main/java", "kind": "main" },
                    { "path": "file:///p/app/src/test/java", "kind": "test" },
                    { "path": "file:///p/app/src/main/resources", "kind": "resources" },
                ]}],
                "dependencies": [
                    { "target": { "kind": "sdk" }, "scope": "compile" },
                    { "target": { "kind": "module", "name": "core" }, "scope": "compile" },
                    { "target": { "kind": "library", "name": "maven:g:a:1" }, "scope": "compile" },
                    { "target": { "kind": "library", "name": "missing" }, "scope": "compile" },
                ],
            },
            "core": {
                "name": "core", "kind": "java",
                "contentRoots": [{ "path": "file:///p/core", "sourceRoots": [
                    { "path": "file:///p/core/src/main/java", "kind": "main" },
                    { "path": "file:///elsewhere/src", "kind": "main" },
                ]}],
                "dependencies": [
                    { "target": { "kind": "library", "name": "maven:g:b:2" }, "scope": "test" },
                ],
            },
            "parent": {
                "name": "parent", "kind": "maven-aggregator",
                "contentRoots": [{ "path": "file:///p", "sourceRoots": [
                    { "path": "file:///p/src/main/java", "kind": "main" },
                ]}],
            },
        },
        "libraries": {
            "maven:g:a:1": {
                "classes": ["file:///m2/a-1.jar"], "sources": ["file:///m2/a-1-sources.jar"],
            },
            "maven:g:b:2": { "classes": ["file:///m2/b-2.jar"] },
        },
    })
}

#[test]
fn java_source_folders_and_used_jars_reach_the_server() {
    let model = Model::read(Path::new("/p"), &project());
    let sources: Vec<&str> = model.source_paths.iter().map(String::as_str).collect();
    assert_eq!(
        sources,
        [
            "app/src/main/java",
            "app/src/test/java",
            "core/src/main/java"
        ]
    );
    assert_eq!(model.libraries.len(), 2);
    assert_eq!(
        model.libraries[&PathBuf::from("/m2/a-1.jar")],
        Some(PathBuf::from("/m2/a-1-sources.jar"))
    );
    assert_eq!(model.libraries[&PathBuf::from("/m2/b-2.jar")], None);

    let settings = model.settings();
    let java = &settings["java"];
    assert_eq!(java["import"]["maven"]["enabled"], json!(false));
    assert_eq!(java["import"]["gradle"]["enabled"], json!(false));
    assert_eq!(
        java["project"]["sourcePaths"][0],
        json!("app/src/main/java")
    );
    assert_eq!(
        java["project"]["referencedLibraries"]["include"],
        json!(["/m2/a-1.jar", "/m2/b-2.jar"])
    );
    assert_eq!(
        java["project"]["referencedLibraries"]["sources"],
        json!({ "/m2/a-1.jar": "/m2/a-1-sources.jar" })
    );
}

#[test]
fn without_a_model_the_server_finds_the_folders_itself() {
    let settings = Model::read(Path::new("/p"), &serde_json::Value::Null).settings();
    assert!(settings["java"]["project"].get("sourcePaths").is_none());
    assert_eq!(
        settings["java"]["project"]["referencedLibraries"]["include"],
        json!([])
    );
    assert_eq!(local("http://x/y"), None);
    assert_eq!(local("file:///a/b"), Some(PathBuf::from("/a/b")));
}
