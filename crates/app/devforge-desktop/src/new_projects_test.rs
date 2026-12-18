use std::sync::{Arc, Mutex};

use devforge_base::Error;
use devforge_plugin_manifest::Manifest;
use serde_json::{Value, json};

use super::*;
use crate::testing::FakeShell;

fn manifest() -> Manifest {
    Manifest::parse(
        r#"schema = 1
[plugin]
id = "com.example.sample"
name = "plugin.name"
version = "1.0.0"
[compatibility]
platform = ">=0.1.0"
"#,
    )
    .expect("manifest")
}

fn payload() -> Value {
    json!({
        "id": "app", "title": "generator.title", "impl": "generator",
        "schema": { "type": "object", "properties": {
            "group": { "type": "string" },
            "parts": { "type": "array", "items": { "type": "string" }, "x-choices": "provider" } } }
    })
}

#[test]
fn generators_are_declared_and_checked() {
    let def = generator_def(&manifest(), &payload()).expect("def");
    assert_eq!(def.id, "com.example.sample/app");
    assert_eq!(def.implementation, "generator");
    let mut bad = payload();
    bad["schema"] = json!({ "type": "string" });
    assert!(generator_def(&manifest(), &bad).is_err());
    bad = payload();
    bad["id"] = json!("a/b");
    assert!(generator_def(&manifest(), &bad).is_err());
    assert!(generator_def(&manifest(), &json!({ "id": "x" })).is_err());
}

#[test]
fn new_folders_are_checked() {
    assert!(valid_name("demo-app"));
    for name in ["", " ", "a/b", "a\\b", "..", "a:", "x."] {
        assert!(!valid_name(name), "{name:?}");
    }
    let dir = tempfile::tempdir().expect("dir");
    assert_eq!(
        target(dir.path(), " demo ").expect("target"),
        dir.path().join("demo")
    );
    std::fs::create_dir(dir.path().join("empty")).expect("empty");
    assert!(target(dir.path(), "empty").is_ok());
    std::fs::write(dir.path().join("taken"), "").expect("taken");
    assert_eq!(
        target(dir.path(), "taken").map_err(|e| e.code().to_string()),
        Err("new-project.exists".to_string())
    );
    assert!(target(std::path::Path::new("relative"), "demo").is_err());
    assert!(target(&dir.path().join("missing"), "demo").is_err());
}

#[test]
fn choices_are_kept_in_the_pages_shape() {
    let answer = json!({ "choices": [
        { "value": "web", "label": "Spring Web", "group": "Web", "extra": 1 },
        { "value": "" }, { "label": "no value" } ] });
    assert_eq!(
        choices_of(&answer),
        vec![json!({ "value": "web", "label": "Spring Web", "detail": null, "group": "Web" })]
    );
}

type Calls = Arc<Mutex<Vec<(String, Value)>>>;

fn generators(fail: bool) -> (NewProjects, Calls) {
    let projects = NewProjects::new(Arc::new(FakeShell::default()), Some("/home/me".into()));
    projects.add(generator_def(&manifest(), &payload()).expect("def"));
    let calls: Calls = Arc::default();
    let seen = Arc::clone(&calls);
    projects.set_caller(move |_plugin, _implementation, method, args, _timeout| {
        seen.lock()
            .expect("calls")
            .push((method.to_string(), args.clone()));
        if method == CHOICES {
            return Ok(json!({ "choices": [{ "value": "a" }] }));
        }
        let folder = std::path::PathBuf::from(args["directory"].as_str().expect("directory"));
        std::fs::write(folder.join("pom.xml"), "<project/>").expect("write");
        if fail {
            Err(Error::new("sample.failed"))
        } else {
            Ok(Value::Null)
        }
    });
    (projects, calls)
}

#[test]
fn projects_are_generated_into_a_new_folder() {
    let (projects, calls) = generators(false);
    let listed = projects.list();
    assert_eq!(listed["location"], "/home/me");
    assert_eq!(listed["generators"][0]["id"], "com.example.sample/app");
    let id = "com.example.sample/app";
    assert_eq!(
        projects.choices(id, "group", &json!({})).expect("none"),
        json!([])
    );
    assert_eq!(
        projects
            .choices(id, "parts", &json!({ "group": "g" }))
            .expect("choices")[0]["value"],
        "a"
    );
    let dir = tempfile::tempdir().expect("dir");
    let answer = projects
        .create(id, dir.path(), "demo", &json!({ "group": "g" }))
        .expect("create");
    assert_eq!(answer["path"], json!(dir.path().join("demo")));
    assert!(dir.path().join("demo/pom.xml").is_file());
    let calls = calls.lock().expect("calls");
    assert_eq!(calls[0].0, CHOICES);
    assert_eq!(
        calls[0].1,
        json!({ "key": "parts", "options": { "group": "g" } })
    );
    assert_eq!(
        (calls[1].0.as_str(), &calls[1].1["name"]),
        (GENERATE, &json!("demo"))
    );
    assert!(
        projects
            .create("com.example.sample/other", dir.path(), "x", &json!({}))
            .is_err()
    );
}

#[test]
fn a_failed_generation_leaves_nothing_behind() {
    let (projects, _) = generators(true);
    let dir = tempfile::tempdir().expect("dir");
    let id = "com.example.sample/app";
    assert!(projects.create(id, dir.path(), "demo", &json!({})).is_err());
    assert!(!dir.path().join("demo").exists());
    std::fs::create_dir(dir.path().join("kept")).expect("kept");
    assert!(projects.create(id, dir.path(), "kept", &json!({})).is_err());
    assert!(dir.path().join("kept").is_dir());
    assert!(!dir.path().join("kept/pom.xml").exists());
}
