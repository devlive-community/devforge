use devforge_plugin_manifest::Manifest;
use serde_json::json;

use super::{
    COMMAND_TYPE, Configuration, GROUP_TYPE, RunTypes, delete, find, folder, list, save, type_def,
};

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

fn command(name: &str, program: &str) -> Configuration {
    Configuration {
        name: name.into(),
        kind: COMMAND_TYPE.into(),
        options: json!({ "program": program }),
        ..Configuration::default()
    }
}

#[test]
fn types_are_declared_checked_and_withdrawn() {
    let types = RunTypes::default();
    let schema = json!({ "type": "object", "properties": { "main": { "type": "string", "minLength": 1 } }, "required": ["main"] });
    let def = type_def(
        &manifest(),
        &json!({ "id": "app", "title": "run.app", "impl": "app", "schema": schema }),
    )
    .expect("type");
    assert_eq!(def.id, "com.example.sample/app");
    types.add(def);
    let ids: Vec<String> = types
        .list()
        .iter()
        .map(|t| t["id"].as_str().unwrap_or_default().to_string())
        .collect();
    assert_eq!(ids, [COMMAND_TYPE, GROUP_TYPE, "com.example.sample/app"]);

    let app = |options| Configuration {
        name: "A".into(),
        kind: "com.example.sample/app".into(),
        options,
        ..Configuration::default()
    };
    assert!(types.check(&app(json!({ "main": "x" }))).is_ok());
    let error = types.check(&app(json!({}))).expect_err("main is required");
    assert_eq!(error.code(), "run.configuration.invalid");
    let unknown = Configuration {
        kind: "x/y".into(),
        ..app(json!({}))
    };
    assert_eq!(
        types.check(&unknown).expect_err("unknown").code(),
        "run.type.unknown"
    );
    let nameless = Configuration {
        name: " ".into(),
        ..app(json!({ "main": "x" }))
    };
    assert_eq!(
        types.check(&nameless).expect_err("no name").code(),
        "run.configuration.no-name"
    );

    types.remove_plugin(manifest().id());
    assert_eq!(types.list().len(), 2, "the platform's types stay");

    for payload in [
        json!({ "id": "a/b", "title": "t", "impl": "x", "schema": { "type": "object" } }),
        json!({ "id": "a", "title": "t", "impl": "", "schema": { "type": "object" } }),
        json!({ "id": "a", "title": "t", "impl": "x", "schema": { "type": "string" } }),
        json!({ "id": "a", "title": "t", "impl": "x", "schema": { "type": "object" }, "y": 1 }),
    ] {
        assert_eq!(
            type_def(&manifest(), &payload).expect_err("refused").code(),
            "plugin.contribution.invalid",
            "{payload}"
        );
    }
}

#[test]
fn configurations_are_kept_one_file_each() {
    let dir = tempfile::tempdir().expect("temp");
    let root = dir.path();
    assert!(list(root).configurations.is_empty());

    save(root, &command("Build all", "make"), None).expect("save");
    save(root, &command("Test", "make"), None).expect("save");
    assert!(folder(root).join("Build_all.toml").is_file());
    let text = std::fs::read_to_string(folder(root).join("Test.toml")).expect("read");
    assert!(text.contains("name = \"Test\""), "{text}");
    assert!(text.contains("[options]"), "{text}");

    // Saving again replaces it.
    save(root, &command("Test", "cargo"), None).expect("again");
    assert_eq!(
        find(root, "Test").expect("find").options["program"],
        json!("cargo")
    );
    // Another may not take its name.
    let taken = save(root, &command("Test", "x"), Some("Build all")).expect_err("taken");
    assert_eq!(taken.code(), "run.configuration.exists");
    // Renaming moves it to a file of the new name.
    save(root, &command("Everything", "make"), Some("Build all")).expect("rename");
    assert!(!folder(root).join("Build_all.toml").exists());
    let names: Vec<String> = list(root)
        .configurations
        .into_iter()
        .map(|c| c.name)
        .collect();
    assert_eq!(names, ["Everything", "Test"]);

    // Files written by hand are read too; broken ones are reported.
    std::fs::write(folder(root).join("broken.toml"), "name = ").expect("write");
    std::fs::write(
        folder(root).join("copy.toml"),
        "name = \"Test\"\ntype = \"x\"\n",
    )
    .expect("write");
    let listing = list(root);
    assert_eq!(listing.configurations.len(), 2);
    let problems: Vec<(&str, &str)> = listing
        .problems
        .iter()
        .map(|p| {
            (
                p.file.as_str(),
                p.error["code"].as_str().unwrap_or_default(),
            )
        })
        .collect();
    assert_eq!(
        problems,
        [
            ("broken.toml", "run.configuration.malformed"),
            ("copy.toml", "run.configuration.duplicate")
        ]
    );

    delete(root, "Everything").expect("delete");
    assert_eq!(
        delete(root, "Everything").expect_err("gone").code(),
        "run.configuration.unknown"
    );
}
