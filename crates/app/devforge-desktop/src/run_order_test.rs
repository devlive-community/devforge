use devforge_base::{Error, Result};
use serde_json::json;

use super::{check, members, rename};
use crate::run_configurations::{COMMAND_TYPE, Configuration, GROUP_TYPE};

fn one(name: &str, before: &[&str]) -> Configuration {
    Configuration {
        name: name.into(),
        kind: COMMAND_TYPE.into(),
        options: json!({ "program": "x" }),
        before: before.iter().map(ToString::to_string).collect(),
        ..Configuration::default()
    }
}

fn group(name: &str, members: &[&str]) -> Configuration {
    Configuration {
        name: name.into(),
        kind: GROUP_TYPE.into(),
        options: json!({ "configurations": members }),
        ..Configuration::default()
    }
}

fn among(all: &[Configuration]) -> impl Fn(&str) -> Result<Configuration> {
    let all = all.to_vec();
    move |name| {
        let found = all.iter().find(|c| c.name == name).cloned();
        found.ok_or_else(|| Error::new("run.configuration.unknown").with("name", name))
    }
}

#[test]
fn a_group_starts_each_of_its_members_once() {
    let all = [
        one("api", &["build"]),
        one("web", &["build"]),
        one("build", &[]),
        group("both", &["api", "web"]),
        group("all", &["web", "both"]),
    ];
    let lookup = among(&all);
    check(&all[4], &lookup).expect("no circle: one is only named twice");
    let names = |c: &Configuration| -> Vec<String> {
        let found = members(c.clone(), &lookup).expect("members");
        found.into_iter().map(|c| c.name).collect()
    };
    assert_eq!(names(&all[4]), ["web", "api"]);
    assert_eq!(names(&all[0]), ["api"]);
}

#[test]
fn circles_and_missing_ones_are_told() {
    let all = [
        one("a", &["b"]),
        one("b", &["g"]),
        group("g", &["a"]),
        one("lost", &["gone"]),
    ];
    let lookup = among(&all);
    let error = check(&all[0], &lookup).expect_err("circle");
    assert_eq!(error.code(), "run.configuration.circular");
    assert!(error.to_string().contains("a → b → g → a"), "{error}");
    let error = check(&all[3], &lookup).expect_err("missing");
    assert_eq!(error.code(), "run.configuration.unknown");
}

#[test]
fn a_new_name_is_put_where_the_old_one_was() {
    let mut a = one("a", &["x", "y"]);
    assert!(rename(&mut a, "x", "z"));
    assert_eq!(a.before, ["z", "y"]);
    let mut g = group("g", &["x"]);
    assert!(rename(&mut g, "x", "z"));
    assert_eq!(g.options["configurations"], json!(["z"]));
    assert!(!rename(&mut g, "x", "z"));
}
