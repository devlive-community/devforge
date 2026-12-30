use std::collections::BTreeMap;
use std::fs;
use std::process::Command;

use super::*;

const SOURCE: &str = r#"import { describe, it, test } from "node:test";
// it("in a comment", () => {})
const quote = /["'(]/;
describe("sum", () => {
  it("adds", () => { call(")"); });
  describe('inner', () => {
    it.skip("it's \"left\"", () => {});
  });
  it("after", () => {});
});
test.each([[1, 2]])("adds %i", (n) => {});
test(
  "on the next line", () => {});
object.test("no test");
test("part ${x}", async (t) => {
"#;

fn how<'a>(only: &'a [String], data: &'a Path) -> How<'a> {
    How {
        only,
        data,
        debug: false,
    }
}

fn found(text: &str) -> Vec<(usize, String)> {
    tests(text)
        .into_iter()
        .map(|test| (test.line, test.names.join(" > ")))
        .collect()
}

#[test]
fn tests_are_read_with_their_suites() {
    let expected = [
        (3, "sum"),
        (4, "sum > adds"),
        (5, "sum > inner"),
        (6, "sum > inner > it's \"left\""),
        (8, "sum > after"),
        (10, "adds %i"),
        (11, "on the next line"),
        (14, "part ${x}"),
    ];
    assert_eq!(
        found(SOURCE),
        expected.map(|(line, name)| (line, name.to_string()))
    );
    assert!(found("const it = test; run(it, \"x\"); /it(\"/").is_empty());
}

#[test]
fn files_of_tests_are_known_by_name_or_import() {
    assert!(has_tests(Path::new("/p/a.test.ts"), ""));
    assert!(has_tests(Path::new("/p/__tests__/a.js"), ""));
    assert!(has_tests(
        Path::new("/p/a.mjs"),
        "import test from 'node:test'"
    ));
    assert!(!has_tests(Path::new("/p/a.ts"), "it(\"x\")"));
    assert!(!has_tests(Path::new("/p/a.test.md"), ""));
    let made = produce(Path::new("/p"), Path::new("/p/a.test.mjs"), SOURCE, 4).expect("made");
    assert_eq!(
        made,
        json!({ "name": "adds", "options": { "file": "a.test.mjs", "names": ["sum", "adds"] } })
    );
    let made = produce(Path::new("/p"), Path::new("/p/a.test.mjs"), SOURCE, 0).expect("made");
    assert_eq!(
        made,
        json!({ "name": "a.test.mjs", "options": { "file": "a.test.mjs" } })
    );
}

#[test]
fn names_become_patterns() {
    let names = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
    assert_eq!(
        chosen(&[names(&["a.b", "adds %i"]), names(&["is ${x} or $y.z!"])]),
        r"^\s*(?:a\.b adds .*|is .* or .*!)(?: |$)"
    );
}

#[test]
fn the_projects_runner_is_used() {
    let dir = tempfile::tempdir().expect("project");
    let (project, data) = (dir.path().join("p"), dir.path().join("my data"));
    let web = project.join("web");
    fs::create_dir_all(web.join("node_modules/vitest")).expect("folders");
    fs::write(web.join("package.json"), "{}").expect("package");
    fs::write(web.join("node_modules/vitest/vitest.mjs"), "").expect("program");
    fs::write(web.join("a.test.ts"), "it('x')").expect("file");
    let find = |name: &str| Some(Path::new("/bin").join(name));
    let mut options = TestOptions {
        file: "web/a.test.ts".into(),
        names: vec!["x".into()],
        ..Default::default()
    };
    let answer = launch(&project, &options, &how(&[], &data), &find).expect("launch");
    assert_eq!(answer["cwd"], json!(web));
    assert_eq!(
        answer["args"][0],
        json!(web.join("node_modules/vitest/vitest.mjs"))
    );
    assert_eq!(answer["args"][3], r"--testNamePattern=^\s*(?:x)(?: |$)");
    assert_eq!(answer["env"]["DEVFORGE_TESTS"], "vitest");
    assert!(data.join("reporter.mjs").is_file());

    // What the file imports counts more than what is installed.
    fs::write(web.join("a.test.ts"), "import { it } from 'node:test'").expect("file");
    let answer = launch(&project, &options, &how(&[], &data), &find).expect("launch");
    assert_eq!(answer["env"]["DEVFORGE_TESTS"], "node");
    assert!(
        answer["args"][1]
            .as_str()
            .expect("reporter")
            .contains("my%20data/reporter.mjs")
    );

    let debug = How {
        debug: true,
        ..how(&[], &data)
    };
    let answer = launch(&project, &options, &debug, &find).expect("launch");
    let args = answer["args"].as_array().expect("args");
    assert!(!args.contains(&json!("--test")));

    options.runner = "jest".into();
    let error = launch(&project, &options, &how(&[], &data), &find).expect_err("not installed");
    assert_eq!(error.code(), "javascript.runner-missing");
}

/// What Node.js's own runner reports of `only`, as the ids' last names and how each ended.
fn run(
    project: &Path,
    options: &TestOptions,
    only: &[String],
) -> Option<BTreeMap<String, (String, Value)>> {
    devforge_node::node::on_path("node")?;
    let data = project.join("data of the plugin");
    let answer = launch(
        project,
        options,
        &how(only, &data),
        &devforge_node::node::on_path,
    )
    .expect("launch");
    let args = answer["args"].as_array().expect("args");
    let mut command = Command::new(answer["command"].as_str().expect("command"));
    command
        .args(args.iter().map(|arg| arg.as_str().expect("text")))
        .current_dir(answer["cwd"].as_str().expect("cwd"));
    for (name, value) in answer["env"].as_object().expect("env") {
        command.env(name, value.as_str().expect("text"));
    }
    // This test may itself run under a test runner of Node.js.
    let output = command
        .env_remove("NODE_TEST_CONTEXT")
        .output()
        .expect("node");
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    let mut ended = BTreeMap::new();
    for line in text.lines() {
        let Some(event) = line.strip_prefix("##devforge-test ") else {
            continue;
        };
        let event: Value = serde_json::from_str(event).expect("event");
        if event["event"] == "finished" {
            let id = event["id"].as_str().expect("id").to_string();
            let name = id.rsplit(NUL).next().unwrap_or_default().to_string();
            assert!(ended.insert(name, (id, event)).is_none(), "ended twice");
        }
    }
    Some(ended)
}

#[test]
fn node_runs_and_reports_them() {
    let dir = tempfile::tempdir().expect("project");
    let file = dir.path().join("a.test.mjs");
    let source = "import { describe, it } from 'node:test';\nimport assert from 'node:assert/strict';\ndescribe('sum', () => {\n  it('adds', () => {});\n  it('fails (always)', () => assert.equal(1, 2));\n  it.skip('later', () => {});\n});\nit('alone', () => {});\n";
    fs::write(&file, source).expect("file");
    let mut options = TestOptions {
        file: "a.test.mjs".into(),
        ..Default::default()
    };
    let Some(all) = run(dir.path(), &options, &[]) else {
        eprintln!("skipped: no Node.js here");
        return;
    };
    let ended = |all: &BTreeMap<String, (String, Value)>| {
        all.iter()
            .filter(|(name, _)| !name.ends_with(".mjs"))
            .map(|(name, (_, event))| {
                format!("{name}: {}", event["status"].as_str().expect("status"))
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        ended(&all),
        [
            "adds: passed",
            "alone: passed",
            "fails (always): failed",
            "later: skipped",
            "sum: failed"
        ]
    );
    let failure = &all["fails (always)"].1;
    assert_eq!(
        (&failure["expected"], &failure["actual"]),
        (&json!("2"), &json!("1"))
    );

    // The one that failed, again.
    let again = run(dir.path(), &options, &[all["fails (always)"].0.clone()]).expect("node");
    assert_eq!(ended(&again), ["fails (always): failed", "sum: failed"]);
    options.names = vec!["alone".into()];
    assert_eq!(
        ended(&run(dir.path(), &options, &[]).expect("node")),
        ["alone: passed"]
    );

    let place = locate(&json!({ "path": file, "names": ["sum", "later"] })).expect("place");
    assert_eq!(place, json!({ "path": file, "line": 6 }));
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
    let dir = tempfile::tempdir().expect("project");
    let project = dir.path();
    let source =
        |name: &str| format!("import {{ it }} from 'node:test';\nit('{name}', () => {{}});\n");
    for (path, name) in [
        ("src/a.test.mjs", "one"),
        ("src/deep/b.test.mjs", "two"),
        ("src/node_modules/c.test.mjs", "three"),
        ("d.test.mjs", "four"),
    ] {
        let path = project.join(path);
        fs::create_dir_all(path.parent().expect("folder")).expect("folder");
        fs::write(path, source(name)).expect("file");
    }
    let made = produce_folder(&folder(project, "src", &["src/a.test.mjs"])).expect("tests");
    assert_eq!(
        (&made["name"], &made["options"]["file"]),
        (&json!("src"), &json!("src"))
    );
    let mut options: TestOptions =
        serde_json::from_value(made["options"].clone()).expect("options");
    if let Some(all) = run(project, &options, &[]) {
        let mut names: Vec<_> = all.keys().filter(|name| !name.ends_with(".mjs")).collect();
        names.sort();
        assert_eq!(names, ["one", "two"]);
    }
    let folder = project.join("src").join("").display().to_string();
    let bin = |name: &str| Some(PathBuf::from("/bin").join(name));
    for (name, program) in [
        ("vitest", "vitest/vitest.mjs"),
        ("jest", "jest/bin/jest.js"),
    ] {
        let program = project.join("node_modules").join(program);
        fs::create_dir_all(program.parent().expect("folder")).expect("folder");
        fs::write(program, "").expect("program");
        options.runner = name.into();
        let answer =
            launch(project, &options, &how(&[], &project.join("data")), &bin).expect("launch");
        let args = answer["args"].as_array().expect("args");
        let part = if name == "jest" {
            regex_of(&folder)
        } else {
            folder.clone()
        };
        assert!(args.contains(&json!(part)), "{answer}");
        assert!(!args.contains(&json!("--runTestsByPath")), "{answer}");
    }
    assert_eq!(regex_of("a.b/(c)"), "a\\.b/\\(c\\)");
}
