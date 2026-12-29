use std::path::Path;
use std::sync::Arc;

use devforge_plugin_manifest::Manifest;
use serde_json::{Value, json};

use super::*;
use crate::executions::Mode;
use crate::run_configurations::{RunTypes, type_def};
use crate::sessions::Windows;
use crate::testing::FakeShell;

const WINDOW: &str = "main";

fn executions(root: &Path, types: &[Value]) -> Arc<Executions> {
    let shell = Arc::new(FakeShell::default());
    let mut projects = shell.projects.lock().expect("projects");
    projects.insert(WINDOW.into(), root.to_path_buf());
    drop(projects);
    let known = Arc::new(RunTypes::default());
    let manifest = Manifest::parse(
        "schema = 1\n[plugin]\nid = \"com.example.sample\"\nname = \"n\"\nversion = \"1.0.0\"\n[compatibility]\nplatform = \">=0.1.0\"\n",
    )
    .expect("manifest");
    for own in types {
        let mut payload = json!({ "title": "t", "impl": own["id"], "schema": { "type": "object" }, "produces": true });
        for (key, value) in own.as_object().expect("type") {
            payload[key] = value.clone();
        }
        known.add(type_def(&manifest, &payload).expect("type"));
    }
    let executions = Executions::new(known, shell, Arc::new(Windows::default()));
    let top = root.to_path_buf();
    executions.set_files(
        |path| std::fs::read_to_string(path).map_err(|_| Error::new("document.not-text")),
        move |_window| {
            ["src/a.sam", "src/a.txt", "other/b.sam"]
                .iter()
                .map(|file| top.join(file))
                .collect()
        },
    );
    executions
}

fn names(items: &[RunItem]) -> Vec<(&str, &str, bool, usize)> {
    let kind = |item: &RunItem| item.kind.rsplit('/').next().map(str::len).unwrap_or(0);
    items
        .iter()
        .map(|i| {
            let short = &i.kind[i.kind.len() - kind(i)..];
            (i.name.as_str(), short, i.tests, i.line)
        })
        .collect()
}

#[test]
fn a_file_runs_its_programs_and_its_tests_as_a_whole() {
    let dir = tempfile::tempdir().expect("temp");
    let runs = executions(
        dir.path(),
        &[
            json!({ "id": "app", "places": [".sam"] }),
            json!({ "id": "check", "places": [".sam"], "tests": true, "insteadOf": ["com.example.sample/file"] }),
            json!({ "id": "file" }),
            json!({ "id": "script", "places": [".txt"] }),
        ],
    );
    runs.set_caller(|_plugin, implementation, method, args, _timeout| {
        let tests = args["text"].as_str().is_some_and(|text| text.contains("test"));
        Ok(match (implementation, method) {
            ("app", "places") => {
                json!({ "places": [{ "line": 1, "name": "Main" }, { "line": 2, "name": "Main" }, { "line": 5, "name": "Other" }] })
            }
            ("check", "places") if tests => {
                json!({ "places": [{ "line": 0, "name": "one" }, { "line": 1, "name": "two" }] })
            }
            (_, "places") => json!({ "places": [] }),
            ("check", "produce") if args["line"] == 2 => json!({ "name": "all of it" }),
            ("file", "produce") if args["text"] != "script" => json!({ "name": "the file" }),
            ("script", "produce") => json!({ "name": "the script" }),
            _ => Value::Null,
        })
    });
    let file = dir.path().join("a.sam");
    std::fs::write(&file, "test").expect("write");
    assert_eq!(
        names(&runs.items(WINDOW, &file).expect("items")),
        [
            ("Main", "app", false, 1),
            ("Other", "app", false, 5),
            // On no line of a test; the type it stands in for is not offered beside it.
            ("all of it", "check", true, 2),
        ]
    );
    std::fs::write(&file, "plain").expect("write");
    assert_eq!(
        names(&runs.items(WINDOW, &file).expect("items")),
        [
            ("Main", "app", false, 1),
            ("Other", "app", false, 5),
            ("the file", "file", false, 0),
        ]
    );
    let script = dir.path().join("a.txt");
    std::fs::write(&script, "script").expect("write");
    assert_eq!(
        names(&runs.items(WINDOW, &script).expect("items")),
        [("the script", "script", false, 0)]
    );
    let outside = tempfile::tempdir().expect("temp");
    let other = outside.path().join("a.sam");
    std::fs::write(&other, "test").expect("write");
    assert!(runs.items(WINDOW, &other).expect("items").is_empty());
}

#[test]
fn a_folder_runs_the_tests_in_it() {
    let dir = tempfile::tempdir().expect("temp");
    let runs = executions(
        dir.path(),
        &[
            json!({ "id": "check", "places": [".sam"], "tests": true, "folders": true }),
            json!({ "id": "never", "places": [".none"], "tests": true, "folders": true }),
        ],
    );
    runs.set_caller(|_plugin, implementation, method, args, _timeout| {
        assert_eq!(implementation, "check", "no file of the other is there");
        if method == "launch" {
            return Ok(json!({ "command": "true" }));
        }
        assert_eq!(method, "folder");
        let files: Vec<&str> = args["files"]
            .as_array()
            .expect("files")
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert_eq!(files.len(), 1, "{files:?}");
        assert!(files[0].ends_with("src/a.sam"), "{files:?}");
        Ok(json!({ "name": "tests in src", "options": {} }))
    });
    let src = dir.path().join("src");
    std::fs::create_dir(&src).expect("folder");
    let items = runs.items(WINDOW, &src).expect("items");
    assert_eq!(names(&items), [("tests in src", "check", true, 0)]);
    let made = runs
        .produce_folder(WINDOW, &src, Some(&items[0].kind))
        .expect("made")
        .expect("one");
    let started = runs.start_made(WINDOW, made, Mode::Run).expect("starts");
    assert_eq!(started["configuration"], "tests in src");
}

#[test]
fn nothing_starts_without_its_sdk() {
    let dir = tempfile::tempdir().expect("temp");
    let runs = executions(
        dir.path(),
        &[json!({ "id": "app", "places": [".sam"], "sdk": "sam" })],
    );
    let there = Arc::new(std::sync::Mutex::new("sam.missing"));
    let now = Arc::clone(&there);
    runs.set_caller(move |_plugin, _implementation, method, args, _timeout| {
        Ok(match method {
            "sdk" => {
                assert_eq!(args["configuration"]["options"]["a"], 1);
                match *now.lock().expect("lock") {
                    "" => Value::Null,
                    code => return Err(Error::new(code)),
                }
            }
            "launch" => json!({ "command": "true" }),
            _ => Value::Null,
        })
    });
    let made = || Configuration {
        name: "Main".into(),
        kind: "com.example.sample/app".into(),
        options: json!({ "a": 1 }),
        ..Configuration::default()
    };
    let error = runs
        .start_made(WINDOW, made(), Mode::Run)
        .expect_err("no SDK");
    assert_eq!(error.code(), "sam.missing");
    assert_eq!(error.param("sdk"), Some(&"sam".into()));
    // A plugin that does not know the question does not stop it.
    for code in ["plugin.extension.unsupported", ""] {
        *there.lock().expect("lock") = code;
        runs.start_made(WINDOW, made(), Mode::Run).expect("starts");
    }
}

#[test]
fn a_line_belongs_to_the_block_around_it() {
    let python = "class A:\n    def test_a(self):\n        one()\n\n        two()\n\n    def helper(self):\n        pass\n\ndef other():\n    pass\n";
    let at = |line| enclosing(python, &[0, 1], line);
    assert_eq!(
        [at(0), at(1), at(2), at(3), at(4)],
        [0, 1, 1, 1, 1].map(Some)
    );
    // The class, not the test above.
    assert_eq!([at(6), at(7)], [Some(0), Some(0)]);
    assert_eq!([at(9), at(10)], [None, None]);

    let java =
        "class A {\n  @Test\n  void a(\n      int b\n  ) {\n    one();\n  }\n\n  int c;\n}\n";
    let at = |line| enclosing(java, &[0, 2], line);
    assert_eq!([at(1), at(3), at(5), at(6)], [Some(2); 4]);
    assert_eq!([at(8), at(9)], [Some(0), Some(0)]);

    let ruby = "describe 'a' do\n  it 'b' do\n    c\n  end\nend\nputs 1\n";
    let at = |line| enclosing(ruby, &[0, 1], line);
    assert_eq!(
        [at(2), at(3), at(4), at(5)],
        [Some(1), Some(1), Some(0), None]
    );
}
