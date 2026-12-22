use std::path::{Path, PathBuf};

use devforge_base::Error;
use serde_json::{Value, json};

use super::{
    Settings, cache_file, classpath, failure, fingerprint, load, parse_settings, poms_of, refine,
    request, save,
};
use crate::import::file_url;

#[test]
fn reads_mirrors_offline_and_profiles_from_settings() {
    let settings = parse_settings(
        "<settings><offline> true </offline><mirrors>\
         <mirror><id>corp</id><url>https://repo.corp/m2</url><mirrorOf>*</mirrorOf></mirror>\
         <mirror><id>broken</id><mirrorOf>*</mirrorOf></mirror></mirrors>\
         <activeProfiles><activeProfile>dev</activeProfile></activeProfiles></settings>",
    );
    assert_eq!(
        settings,
        Settings {
            offline: true,
            mirrors: vec![("corp".into(), "https://repo.corp/m2".into(), "*".into())],
            active_profiles: vec!["dev".into()],
            inactive_profiles: Vec::new(),
        }
    );
    assert_eq!(parse_settings("not xml"), Settings::default());
    let asked = request(
        &[PathBuf::from("/p/pom.xml")],
        Path::new("/home/.m2/repository"),
        &settings,
    );
    assert_eq!(
        asked,
        json!({
            "poms": ["/p/pom.xml"],
            "localRepository": "/home/.m2/repository",
            "offline": true,
            "mirrors": [{ "id": "corp", "url": "https://repo.corp/m2", "mirrorOf": "*" }],
            "activeProfiles": ["dev"],
            "inactiveProfiles": [],
        })
    );
}

#[test]
fn the_answer_is_kept_while_the_poms_stay_the_same() {
    let temp = tempfile::tempdir().expect("temp");
    let root = temp.path().join("project");
    std::fs::create_dir_all(&root).expect("root");
    let pom = root.join("pom.xml");
    std::fs::write(&pom, "<project/>").expect("pom");
    let poms = vec![pom.clone()];
    let first = fingerprint(&poms, "", "");
    assert_eq!(first, fingerprint(&poms, "", ""));
    assert_ne!(first, fingerprint(&poms, "<settings/>", ""));
    assert_ne!(first, fingerprint(&poms, "", r#"{"offline":true}"#));

    let data = temp.path().join("data");
    let answer = json!({ "modules": [] });
    save(&data, &root, &first, &answer).expect("save");
    assert!(cache_file(&data, &root).is_file());
    assert_eq!(load(&data, &root), Some((first.clone(), answer)));
    assert_eq!(load(&data, &temp.path().join("other")), None);

    std::fs::write(&pom, "<project><modules/></project>").expect("pom");
    assert_ne!(first, fingerprint(&poms, "", ""));
}

#[test]
fn the_sidecar_gets_the_packages_jars() {
    let temp = tempfile::tempdir().expect("temp");
    std::fs::create_dir_all(temp.path().join("lib")).expect("lib");
    for name in ["b.jar", "a.jar", "notes.txt"] {
        std::fs::write(temp.path().join("lib").join(name), "").expect("file");
    }
    assert_eq!(classpath(temp.path()), ["lib/a.jar", "lib/b.jar"]);
    assert!(classpath(&temp.path().join("missing")).is_empty());
}

#[test]
fn foreign_failures_are_told_in_the_plugins_words() {
    assert_eq!(
        failure(Error::new("bridge.runtime-undecided")).code(),
        "maven.full-import-failed"
    );
    assert_eq!(failure(Error::new("maven.io")).code(), "maven.io");
    assert_eq!(failure(Error::cancelled()).code(), Error::CANCELLED);
}

fn fast_module(name: &str, dir: &Path, group: &str) -> Value {
    json!({
        "name": name,
        "kind": "java",
        "contentRoots": [{ "path": file_url(dir), "sourceRoots": [], "excluded": [] }],
        "dependencies": [
            { "target": { "kind": "sdk" }, "scope": "compile" },
            { "target": { "kind": "library", "name": "maven:old:lib:1" }, "scope": "compile" },
        ],
        "properties": { "maven": {
            "groupId": group,
            "artifactId": name,
            "version": "${revision}",
            "pom": dir.join("pom.xml").display().to_string(),
        } },
    })
}

fn dependency(group: &str, artifact: &str, scope: &str, file: Option<&Path>) -> Value {
    let mut entry = json!({
        "groupId": group,
        "artifactId": artifact,
        "version": "1.0",
        "classifier": "",
        "extension": "jar",
        "scope": scope,
        "optional": false,
    });
    if let Some(file) = file {
        entry["file"] = json!(file.display().to_string());
    }
    entry
}

#[test]
fn refines_the_fast_model_with_what_maven_resolved() {
    let temp = tempfile::tempdir().expect("temp");
    let app = temp.path().join("app");
    let core = temp.path().join("core");
    let other = temp.path().join("other");
    for dir in [&app, &core, &other] {
        std::fs::create_dir_all(dir.join("src/main/java")).expect("dirs");
    }
    std::fs::create_dir_all(app.join("src/gen")).expect("gen");
    let repo = temp.path().join("repo/org/x/lib/1.0");
    std::fs::create_dir_all(&repo).expect("repo");
    let jar = repo.join("lib-1.0.jar");
    std::fs::write(&jar, "").expect("jar");
    std::fs::write(repo.join("lib-1.0-sources.jar"), "").expect("sources");

    let model = json!({
        "modules": [
            fast_module("app", &app, "org.p"),
            fast_module("core", &core, "org.p"),
            fast_module("other", &other, "org.p"),
        ],
        "libraries": [{ "name": "maven:old:lib:1", "coordinates": "old:lib:1" }],
    });
    let mut pom_dependency = dependency("org.y", "parent", "compile", None);
    pom_dependency["extension"] = json!("pom");
    let answer = json!({ "modules": [
        {
            "pom": app.join("pom.xml").display().to_string(),
            "version": "2.0",
            "build": {
                "sourceDirectory": app.join("src/gen").display().to_string(),
                "testSourceDirectory": app.join("src/test/java").display().to_string(),
                "directory": app.join("out").display().to_string(),
                "outputDirectory": app.join("out/bin").display().to_string(),
                "resources": [app.join("../core/src/main/java").display().to_string()],
                "testResources": [],
            },
            "compiler": { "release": "17", "source": "1.8" },
            "dependencies": [
                dependency("org.p", "core", "compile", None),
                dependency("org.p", "app", "compile", None),
                dependency("org.x", "lib", "compile", Some(&jar)),
                dependency("org.x", "lib", "test", Some(&jar)),
                dependency("org.y", "gone", "runtime", None),
                dependency("org.y", "bom", "import", None),
                pom_dependency,
            ],
            "problems": [],
        },
        {
            "pom": core.join("pom.xml").display().to_string(),
            "version": "2.0",
            "build": {},
            "compiler": { "source": "11" },
            "dependencies": [],
            "problems": [],
        },
    ] });
    let refined = refine(&model, &answer);
    let modules = refined["modules"].as_array().expect("modules");
    let app_module = &modules[0];
    assert_eq!(
        app_module["dependencies"],
        json!([
            { "target": { "kind": "sdk" }, "scope": "compile" },
            { "target": { "kind": "module", "name": "core" }, "scope": "compile" },
            { "target": { "kind": "library", "name": "maven:org.x:lib:1.0" }, "scope": "compile" },
            { "target": { "kind": "library", "name": "maven:org.y:gone:1.0" }, "scope": "runtime" },
        ])
    );
    assert_eq!(
        app_module["contentRoots"][0]["sourceRoots"],
        json!([{ "path": file_url(&app.join("src/gen")), "kind": "main" }])
    );
    assert_eq!(
        app_module["contentRoots"][0]["excluded"],
        json!([file_url(&app.join("out"))])
    );
    assert_eq!(app_module["properties"]["java"]["languageLevel"], "17");
    assert_eq!(
        app_module["properties"]["java"]["output"],
        json!(file_url(&app.join("out/bin")))
    );
    assert_eq!(app_module["properties"]["maven"]["version"], "2.0");
    assert_eq!(app_module["properties"]["maven"]["resolved"], true);
    assert_eq!(modules[1]["properties"]["java"]["languageLevel"], "11");
    assert_eq!(
        modules[1]["dependencies"],
        json!([{ "target": { "kind": "sdk" }, "scope": "compile" }])
    );
    // A module Maven could not read stays as the fast import saw it.
    assert_eq!(modules[2], model["modules"][2]);

    let libraries = refined["libraries"].as_array().expect("libraries");
    let names: Vec<&str> = libraries
        .iter()
        .filter_map(|l| l["name"].as_str())
        .collect();
    assert_eq!(
        names,
        [
            "maven:old:lib:1",
            "maven:org.x:lib:1.0",
            "maven:org.y:gone:1.0"
        ]
    );
    assert_eq!(
        libraries[1],
        json!({
            "name": "maven:org.x:lib:1.0",
            "coordinates": "org.x:lib:1.0",
            "classes": [file_url(&jar)],
            "sources": [file_url(&repo.join("lib-1.0-sources.jar"))],
        })
    );
    assert!(libraries[2].get("classes").is_none());
}

#[test]
fn lists_the_poms_of_the_fast_model() {
    let model = json!({ "modules": [
        { "properties": { "maven": { "pom": "/p/pom.xml" } } },
        { "properties": {} },
        { "properties": { "maven": { "pom": "/p/a/pom.xml" } } },
    ] });
    assert_eq!(
        poms_of(&model),
        [PathBuf::from("/p/pom.xml"), PathBuf::from("/p/a/pom.xml")]
    );
}
