use std::path::{Path, PathBuf};

use serde_json::json;

use super::{Jdk, Model, Runtime, local, runtimes};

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
    assert_eq!(java["completion"]["guessMethodArguments"], json!("off"));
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

#[test]
fn modules_from_maven_or_gradle_turn_on_the_servers_own_importer() {
    let read = |sources: &[&str]| {
        let modules: serde_json::Map<String, serde_json::Value> = sources
            .iter()
            .enumerate()
            .map(|(i, source)| {
                (
                    format!("m{i}"),
                    json!({ "name": format!("m{i}"), "kind": "java", "source": source }),
                )
            })
            .collect();
        Model::read(
            Path::new("/p"),
            &json!({ "modules": modules, "libraries": {} }),
        )
    };
    let maven = read(&["maven"]);
    assert_eq!(maven.imports(), (true, false));
    let settings = maven.settings();
    assert_eq!(settings["java"]["import"]["maven"]["enabled"], json!(true));
    assert_eq!(
        settings["java"]["import"]["gradle"]["enabled"],
        json!(false)
    );
    assert_eq!(
        read(&["org.devlive.devforge.gradle/gradle"]).imports(),
        (false, true)
    );
    assert_eq!(
        read(&["manual"]).imports(),
        (false, false),
        "plain folders: the invisible project"
    );
    assert_eq!(read(&["maven", "gradle"]).imports(), (true, true));
}

/// A JDK of `version` in a folder of its own under `root`, with sources when `sources`.
fn jdk(root: &Path, name: &str, version: &str, sources: bool) -> Jdk {
    let home = root.join(name);
    std::fs::create_dir_all(home.join("lib")).expect("home");
    if sources {
        std::fs::write(home.join("lib/src.zip"), b"").expect("src.zip");
    }
    Jdk {
        home,
        version: version.to_string(),
    }
}

#[test]
fn each_java_version_gets_one_runtime_the_projects_jdk_the_default() {
    let root = tempfile::tempdir().expect("root");
    let root = root.path();
    let older_21 = jdk(root, "a", "21.0.5+11", true);
    let newer_21 = jdk(root, "b", "21.0.8+9", true);
    let bare_21 = jdk(root, "c", "21.0.9+1", false);
    let java_8 = jdk(root, "d", "1.8.0_202", true);
    let java_17 = jdk(root, "e", "17.0.12+1", false);
    let all = [&older_21, &newer_21, &bare_21, &java_8, &java_17].map(Clone::clone);

    let runtime = |name: &str, jdk: &Jdk, default: bool| Runtime {
        name: name.to_string(),
        path: jdk.home.clone(),
        default,
    };
    // The newest with sources for each version; the project's JDK the default.
    assert_eq!(
        runtimes(&all, Some(&java_17.home)),
        vec![
            runtime("JavaSE-1.8", &java_8, false),
            runtime("JavaSE-17", &java_17, true),
            runtime("JavaSE-21", &newer_21, false),
        ]
    );
    // The project's JDK stands for its version even when another is newer.
    assert_eq!(
        runtimes(&all, Some(&older_21.home))[2],
        runtime("JavaSE-21", &older_21, true)
    );
    // With no JDK of its own, the project leaves the default to the server.
    assert!(runtimes(&all, None).iter().all(|runtime| !runtime.default));
    assert!(runtimes(&[], None).is_empty());
}

#[test]
fn runtimes_are_configured_only_when_there_are_some() {
    let mut model = Model::default();
    assert_eq!(
        model.settings()["java"]["configuration"],
        json!({ "updateBuildConfiguration": "disabled" })
    );
    model.runtimes = vec![
        Runtime {
            name: "JavaSE-17".to_string(),
            path: PathBuf::from("/jdk/17"),
            default: false,
        },
        Runtime {
            name: "JavaSE-21".to_string(),
            path: PathBuf::from("/jdk/21"),
            default: true,
        },
    ];
    assert_eq!(
        model.settings()["java"]["configuration"]["runtimes"],
        json!([
            { "name": "JavaSE-17", "path": "/jdk/17" },
            { "name": "JavaSE-21", "path": "/jdk/21", "default": true },
        ])
    );
}

#[test]
fn hidden_folders_of_the_project_are_left_out_of_the_server_imports() {
    let settings = Model::read(Path::new("/work/shop"), &project()).settings();
    let exclusions = &settings["java"]["import"]["exclusions"];
    assert_eq!(exclusions[0], json!("**/node_modules/**"), "{exclusions}");
    assert!(
        exclusions
            .as_array()
            .is_some_and(|e| e.contains(&json!("/work/shop/.*/**"))
                && e.contains(&json!("/work/shop/**/.*/**"))),
        "{exclusions}"
    );
    // Characters a glob reads are matched as they are.
    assert_eq!(
        super::exclusions(Some(Path::new("/w/a[1]{x}")))[4],
        "/w/a\\[1\\]\\{x\\}/.*/**"
    );
    assert_eq!(super::exclusions(None).len(), 4);
}
