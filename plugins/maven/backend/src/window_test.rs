use std::path::Path;

use serde_json::json;

use super::{Options, apply, load_options, prefix, save_options, view};
use crate::full::{Settings, request};

#[test]
fn plugins_are_known_by_their_prefix() {
    assert_eq!(prefix("maven-compiler-plugin"), "compiler");
    assert_eq!(prefix("spring-boot-maven-plugin"), "spring-boot");
    assert_eq!(prefix("exec"), "exec");
}

#[test]
fn choices_are_kept_for_their_project() {
    let temp = tempfile::tempdir().expect("temp");
    let root = temp.path().join("project");
    assert_eq!(load_options(temp.path(), &root), Options::default());
    let mut options = Options {
        offline: true,
        ..Options::default()
    };
    options.set_profile("dev", Some(true));
    options.set_profile("ci", Some(false));
    save_options(temp.path(), &root, &options).expect("save");
    assert_eq!(load_options(temp.path(), &root), options);
    assert_eq!(
        load_options(temp.path(), &temp.path().join("other")),
        Options::default()
    );
    options.set_profile("ci", None);
    assert_eq!(options.profiles.len(), 1);
}

#[test]
fn choices_go_into_the_full_import() {
    let settings = Settings {
        active_profiles: vec!["ci".into(), "dev".into()],
        ..Settings::default()
    };
    let mut options = Options {
        offline: true,
        ..Options::default()
    };
    options.set_profile("ci", Some(false));
    options.set_profile("fast", Some(true));
    let applied = apply(&settings, &options);
    assert!(applied.offline);
    assert_eq!(applied.active_profiles, ["dev", "fast"]);
    assert_eq!(applied.inactive_profiles, ["ci"]);
    let asked = request(&[], Path::new("/r"), &applied);
    assert_eq!(asked["inactiveProfiles"], json!(["ci"]));
    assert_eq!(asked["offline"], json!(true));
    assert_ne!(options.fingerprint(), Options::default().fingerprint());
}

fn model() -> serde_json::Value {
    json!({ "modules": [
        { "name": "app", "properties": { "maven": {
            "groupId": "g", "artifactId": "app", "version": "1", "packaging": "pom",
            "pom": "/p/pom.xml", "name": "The App" } } },
        { "name": "core", "properties": { "maven": {
            "groupId": "g", "artifactId": "core", "version": "1", "packaging": "jar",
            "pom": "/p/core/pom.xml" } } },
    ] })
}

#[test]
fn the_window_shows_the_fast_model_until_the_full_import_answers() {
    let shown = view(Path::new("/p"), &model(), None, &Options::default(), true);
    assert_eq!(shown["resolved"], json!(false));
    assert_eq!(shown["importing"], json!(true));
    assert_eq!(shown["modules"][0]["displayName"], json!("The App"));
    assert_eq!(shown["modules"][1]["displayName"], json!("core"));
    assert_eq!(shown["modules"][1]["dependencies"], json!(null));
    assert_eq!(shown["lifecycle"][0], json!("clean"));
    assert_eq!(shown["profiles"], json!([]));
}

#[test]
fn the_window_shows_what_maven_resolved() {
    let answer = json!({ "modules": [
        { "pom": "/p/pom.xml", "profiles": [{ "id": "dev", "active": false }], "plugins": [],
          "tree": [], "problems": [] },
        { "pom": "/p/core/pom.xml",
          "profiles": [{ "id": "dev", "active": true }, { "id": "ci", "active": false }],
          "plugins": [{ "groupId": "org.apache.maven.plugins",
                        "artifactId": "maven-surefire-plugin", "version": "3.2.5",
                        "goals": ["test"] }],
          "tree": [{ "groupId": "a", "artifactId": "b", "version": "2", "classifier": "",
                     "scope": "compile", "optional": false, "children": [
                        { "groupId": "c", "artifactId": "d", "version": "3",
                          "classifier": "tests", "scope": "test", "optional": true, "omitted": "4",
                          "children": [] }] }],
          "problems": [{ "pom": "/p/core/pom.xml", "message": "x" }] },
    ] });
    let mut options = Options::default();
    options.set_profile("old", Some(true));
    let shown = view(Path::new("/p"), &model(), Some(&answer), &options, false);
    assert_eq!(shown["resolved"], json!(true));
    assert_eq!(
        shown["profiles"],
        json!([
            { "id": "dev", "active": true, "chosen": null },
            { "id": "ci", "active": false, "chosen": null },
            { "id": "old", "active": false, "chosen": true },
        ])
    );
    let core = &shown["modules"][1];
    assert_eq!(core["problems"], json!(1));
    assert_eq!(
        core["plugins"][0],
        json!({ "name": "org.apache.maven.plugins:maven-surefire-plugin", "prefix": "surefire",
                "version": "3.2.5", "goals": ["test"] })
    );
    assert_eq!(core["dependencies"][0]["name"], json!("a:b"));
    assert_eq!(
        core["dependencies"][0]["children"][0],
        json!({ "name": "c:d:tests", "version": "3", "scope": "test", "optional": true,
                "omitted": "4", "managedFrom": null, "children": [] })
    );
}
