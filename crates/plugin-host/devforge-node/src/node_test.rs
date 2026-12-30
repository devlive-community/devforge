use std::fs;

use super::*;

#[test]
fn a_projects_node_goes_before_that_on_the_path() {
    let dir = tempfile::tempdir().expect("dir");
    let ending = if cfg!(windows) { ".exe" } else { "" };
    let node = dir.path().join(format!("node{ending}"));
    let npm = dir.path().join(format!("npm{ending}"));
    for program in [&node, &npm] {
        fs::write(program, "").expect("write");
    }
    let own = Node::of(&json!({ "executables": { "node": node } }));
    assert_eq!(own.find("node"), Some(node));
    assert_eq!(own.find("npm"), Some(npm));
    let launch = own.first(json!({ "env": {} }));
    let path = launch["env"]["PATH"].as_str().expect("path");
    let first = std::env::split_paths(path).next();
    assert_eq!(first.as_deref(), Some(dir.path()));
    let said = json!({ "env": { "PATH": "/mine" } });
    assert_eq!(own.first(said.clone()), said);

    let none = Node::of(&Value::Null);
    assert_eq!(none.find("node"), on_path("node"));
    assert_eq!(none.first(json!({ "env": {} })), json!({ "env": {} }));
}
