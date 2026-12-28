use std::fs;
use std::path::PathBuf;

use super::*;

fn put(path: &Path) {
    fs::create_dir_all(path.parent().expect("parent")).expect("folder");
    fs::write(path, "").expect("write");
}

#[test]
fn the_users_server_comes_before_a_downloaded_one() {
    let dir = tempfile::tempdir().expect("dir");
    let own = dir.path().join("own");
    put(&own);
    let node = |name: &str| (name == "node").then(|| PathBuf::from("/bin/node"));
    let all = |name: &str| Some(Path::new("/bin").join(name));
    let text = own.display().to_string();
    let start = |own: &str, find: &Find<'_>| launch(own, dir.path(), find);

    let answer = start(&text, &all).expect("own").expect("there");
    assert_eq!(answer, json!({ "command": own, "args": ["--stdio"] }));
    let answer = start("", &all).expect("path").expect("there");
    assert_eq!(
        answer["command"],
        json!(Path::new("/bin").join("pyright-langserver"))
    );
    assert_eq!(start("", &node).expect("wait"), None);
    let error = start("", &|_| None).expect_err("no Node.js");
    assert_eq!(error.code(), "python.node-missing");
    let error = start("/gone", &all).expect_err("gone");
    assert_eq!(error.code(), "python.server-missing");

    let entry = dir.path().join("pyright").join(PYRIGHT.version);
    let entry = entry.join("package").join("langserver.index.js");
    put(&entry);
    let answer = start("", &node).expect("ready").expect("there");
    assert_eq!(answer["command"], "/bin/node");
    let started = answer["args"][0].as_str().expect("a path");
    assert_eq!(Path::new(started), entry);
    assert_eq!(answer["args"][1], "--stdio");
}

#[test]
fn a_projects_own_interpreter_is_not_run_by_the_server() {
    let dir = tempfile::tempdir().expect("dir");
    let project = dir.path();
    let environment = project.join(".venv");
    let packages = if cfg!(windows) {
        environment.join("Lib").join("site-packages")
    } else {
        environment.join("lib/python3.12/site-packages")
    };
    put(&environment.join("pyvenv.cfg"));
    put(&packages.join("a.py"));
    let find = |name: &str| (name == "python3").then(|| PathBuf::from("/bin/python3"));
    let python = settings(project, "", &find)["python"].clone();
    assert_eq!(python["pythonPath"], "/bin/python3");
    assert_eq!(python["analysis"]["extraPaths"], json!([packages]));

    put(&project.join("mine/python"));
    let python = settings(project, "mine/python", &find)["python"].clone();
    assert_eq!(python["pythonPath"], json!(project.join("mine/python")));
    assert_eq!(python["analysis"]["extraPaths"], json!([]));
}
