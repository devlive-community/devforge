use std::collections::BTreeMap;
use std::fs;
use std::process::Command;

use super::*;
use crate::interpreter::{ask, installed, on_path};

const ORDER: &str = r#"import unittest
import pytest


def test_same():
    assert 1 + 1 == 2


def test_other():
    print("no line end", end="")
    total = {"a": 1}
    assert total == {"a": 2}


@pytest.mark.parametrize("n", ["x::y", "z"])
def test_each(n):
    assert n != "z"


@pytest.mark.skip(reason="later")
def test_left():
    pass


class TestOrder:
    def test_in_class(self):
        pass


@pytest.fixture
def broken():
    raise RuntimeError("no fixture")


def test_fixture(broken):
    pass
"#;

const CASES: &str = r#"import unittest


class Sums(unittest.TestCase):
    def test_adds(self):
        self.assertEqual(1 + 1, 2)

    def test_differs(self):
        self.assertEqual(3, 4)

    @unittest.skip("later")
    def test_left(self):
        pass

    def test_parts(self):
        for n in range(3):
            with self.subTest(n=n):
                self.assertNotEqual(n, 1)


class Broken(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        raise RuntimeError("no class")

    def test_never(self):
        pass
"#;

/// Every test's name and how it went, and the last word on each node by its id.
type Told = (Vec<String>, BTreeMap<String, Value>);

fn run(project: &Path, program: Program) -> Told {
    let answer = program.launch();
    let mut command = Command::new(answer["command"].as_str().expect("command"));
    for arg in answer["args"].as_array().expect("args") {
        command.arg(arg.as_str().expect("arg"));
    }
    for (name, value) in answer["env"].as_object().expect("env") {
        command.env(name, value.as_str().expect("value"));
    }
    // The tests of this plugin may themselves be run so.
    command.env_remove("PYTEST_ADDOPTS");
    let output = command
        .current_dir(answer["cwd"].as_str().expect("cwd"))
        .output()
        .expect("run");
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    let mut nodes: BTreeMap<String, Value> = BTreeMap::new();
    for line in text.lines() {
        let Some((_, event)) = line.split_once("##devforge-test ") else {
            continue;
        };
        let event: Value = serde_json::from_str(event).expect("event");
        let id = event["id"].as_str().expect("id").to_string();
        let node = nodes.entry(id).or_insert_with(|| json!({}));
        for (key, value) in event.as_object().expect("object") {
            node[key] = value.clone();
        }
    }
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(!nodes.is_empty(), "{text}\n{errors}");
    let mut tests: Vec<String> = nodes
        .values()
        .filter(|node| node["kind"] == "test")
        .map(|node| {
            let status = node["status"].as_str().unwrap_or("running");
            format!("{} {status}", node["name"].as_str().expect("name"))
        })
        .collect();
    tests.sort();
    assert!(
        nodes.values().all(|node| node["event"] == "finished"),
        "{text}"
    );
    for node in nodes.values().filter(|node| node["kind"] == "suite") {
        let path = Path::new(node["location"]["path"].as_str().expect("path"));
        assert!(path.starts_with(project), "{path:?}");
    }
    (tests, nodes)
}

fn named<'a>(told: &'a Told, name: &str) -> &'a Value {
    let named = |node: &&Value| node["name"] == name;
    told.1.values().find(named).expect("node")
}

fn tests(project: &Path, python: &Path, options: Value, only: &[String]) -> Result<Told> {
    let runner = runner(&project.join(".data")).expect("runner");
    let own = python.display().to_string();
    let how = How {
        only,
        runner: &runner,
        interpreter: &own,
    };
    let options = serde_json::from_value(options).expect("options");
    let (program, _) = program(project, &options, &how, &on_path, &ask)?;
    Ok(run(project, program))
}

/// The Python that has pytest on this computer, if one has.
fn with_pytest() -> Option<PathBuf> {
    let beside = |program: PathBuf| -> Option<PathBuf> {
        let text = fs::read_to_string(program).ok()?;
        Some(PathBuf::from(
            text.lines().next()?.strip_prefix("#!")?.trim(),
        ))
    };
    installed(&on_path)
        .into_iter()
        .chain(on_path("pytest").and_then(beside))
        .find(|python| ask(python).is_ok_and(|has| has.pytest))
}

#[test]
fn pytest_tells_of_every_test() {
    let Some(python) = with_pytest() else {
        eprintln!("skipped: no pytest");
        return;
    };
    let dir = tempfile::tempdir().expect("dir");
    let project = dir.path();
    let file = project.join("api/tests/test_order.py");
    fs::create_dir_all(file.parent().expect("parent")).expect("folder");
    fs::write(&file, ORDER).expect("write");
    fs::write(project.join("api/pytest.ini"), "[pytest]\n").expect("write");
    let options = json!({ "file": "api/tests/test_order.py" });
    let told = tests(project, &python, options.clone(), &[]).expect("run");
    let expected = [
        "test_each[x::y] passed",
        "test_each[z] failed",
        "test_fixture failed",
        "test_in_class passed",
        "test_left skipped",
        "test_other failed",
        "test_same passed",
    ];
    assert_eq!(told.0, expected);
    let other = named(&told, "test_other");
    assert_eq!(other["expected"], "{'a': 2}");
    assert_eq!(other["actual"], "{'a': 1}");
    assert_eq!(
        other["location"],
        json!({ "path": file, "names": ["test_other"] })
    );
    assert!(
        named(&told, "test_fixture")["message"]
            .as_str()
            .is_some_and(|m| m.contains("no fixture"))
    );
    assert_eq!(named(&told, "TestOrder")["status"], "passed");
    let place = locate(&named(&told, "test_each[z]")["location"]).expect("place");
    assert_eq!(place, json!({ "path": file, "line": 16 }));

    // Again only what failed, by its id.
    let id = named(&told, "test_each[z]")["id"].as_str().expect("id");
    let told = tests(project, &python, options, &[id.to_string()]).expect("run");
    assert_eq!(told.0, ["test_each[z] failed"]);
    let one = json!({ "file": "api/tests/test_order.py", "names": ["TestOrder"] });
    let told = tests(project, &python, one, &[]).expect("run");
    assert_eq!(told.0, ["test_in_class passed"]);

    fs::write(&file, "import nothing_here\n").expect("write");
    let told = tests(project, &python, json!({}), &[]).expect("run");
    assert_eq!(told.0, ["test_order.py failed"]);
    let message = named(&told, "test_order.py")["message"].clone();
    assert!(message.as_str().is_some_and(|m| m.contains("nothing_here")));
}

#[test]
fn unittest_tells_of_every_test() {
    let Some(python) = installed(&on_path) else {
        eprintln!("skipped: no Python");
        return;
    };
    let dir = tempfile::tempdir().expect("dir");
    let project = dir.path();
    let package = project.join("shop");
    fs::create_dir_all(&package).expect("folder");
    fs::write(package.join("__init__.py"), "").expect("write");
    fs::write(package.join("test_sums.py"), CASES).expect("write");
    let options = json!({ "runner": "unittest", "file": "shop/test_sums.py" });
    let told = tests(project, &python, options.clone(), &[]).expect("run");
    let expected = [
        "setUpClass (shop.test_sums.Broken) failed",
        "test_adds passed",
        "test_differs failed",
        "test_left skipped",
        "test_parts failed",
    ];
    assert_eq!(told.0, expected);
    let differs = named(&told, "test_differs");
    assert_eq!(
        (&differs["actual"], &differs["expected"]),
        (&json!("3"), &json!("4"))
    );
    assert_eq!(named(&told, "Sums")["status"], "failed");

    let id = differs["id"].as_str().expect("id").to_string();
    let told = tests(project, &python, options, &[id]).expect("run");
    assert_eq!(told.0, ["test_differs failed"]);
    let all = json!({ "runner": "unittest", "arguments": ["-k", "adds"] });
    let told = tests(project, &python, all, &[]).expect("run");
    assert_eq!(told.0, ["test_adds passed"]);

    fs::write(package.join("test_sums.py"), "import nothing_here\n").expect("write");
    let options = json!({ "runner": "unittest", "file": "shop/test_sums.py" });
    let told = tests(project, &python, options, &[]).expect("run");
    assert_eq!(told.0.len(), 1);
    assert!(told.0[0].ends_with("failed"), "{:?}", told.0);
}

#[test]
fn a_file_offers_its_tests() {
    let project = Path::new("/p");
    let path = project.join("tests/test_order.py");
    let lines: Vec<_> = places(&path, ORDER)
        .iter()
        .map(|place| place["line"].clone())
        .collect();
    assert_eq!(lines, [4, 8, 15, 20, 24, 25, 34].map(|line| json!(line)));
    assert_eq!(
        produce(project, &path, ORDER, 25),
        Some(json!({
            "name": "TestOrder.test_in_class",
            "options": { "file": "tests/test_order.py", "names": ["TestOrder", "test_in_class"] },
        }))
    );
    let whole = produce(project, &path, ORDER, 0).expect("file");
    assert_eq!(whole["options"], json!({ "file": "tests/test_order.py" }));
    assert_eq!(produce(project, &project.join("a.py"), "x = 1", 0), None);
}

fn folder(project: &Path, path: &str, files: &[&str]) -> TestFolder {
    TestFolder {
        project: project.to_path_buf(),
        path: project.join(path),
        files: files.iter().map(|file| project.join(file)).collect(),
    }
}

#[test]
fn a_folder_of_tests_is_run() {
    let dir = tempfile::tempdir().expect("dir");
    let project = dir.path();
    for (path, text) in [
        ("shop/__init__.py", ""),
        ("shop/test_sums.py", CASES),
        ("shop/inner/__init__.py", ""),
        (
            "shop/inner/test_more.py",
            "import unittest\n\nclass More(unittest.TestCase):\n    def test_more(self):\n        pass\n",
        ),
        ("other/__init__.py", ""),
        (
            "other/test_not.py",
            "import unittest\n\nclass Not(unittest.TestCase):\n    def test_not(self):\n        pass\n",
        ),
    ] {
        let path = project.join(path);
        fs::create_dir_all(path.parent().expect("folder")).expect("folder");
        fs::write(path, text).expect("write");
    }
    let inner = folder(project, "shop/inner", &["shop/inner/test_more.py"]);
    let made = produce_folder(&inner).expect("tests");
    assert_eq!(
        made,
        json!({ "name": "shop/inner", "options": { "file": "shop/inner" } })
    );
    assert_eq!(
        produce_folder(&folder(project, "shop", &["shop/__init__.py"])),
        None
    );
    let Some(python) = installed(&on_path) else {
        eprintln!("skipped: no Python");
        return;
    };
    let options = json!({ "runner": "unittest", "file": "shop/inner" });
    let told = tests(project, &python, options, &[]).expect("run");
    assert_eq!(told.0, ["test_more passed"]);
    let options = json!({ "runner": "unittest", "file": "shop" });
    let told = tests(project, &python, options, &[]).expect("run");
    assert_eq!(told.0.len(), 6, "{:?}", told.0);
    if let Some(python) = with_pytest() {
        let options = json!({ "runner": "pytest", "file": "shop/inner" });
        let told = tests(project, &python, options, &[]).expect("run");
        assert_eq!(told.0, ["test_more passed"]);
    }
}
