use super::*;

fn rules() -> Rules {
    let payload = json!({
        "root": ["toy.json"],
        "file": ["./toy", "test", "{path}"],
        "folder": ["./toy", "test", "{path}"],
        "env": { "TOY_FILE": "{file}" },
        "lines": [{ "pattern": r#"^\s*test "(?<name>[^"]+)""#,
            "command": ["./toy", "test", "{path}:{line}", "--only", "^{name:regex}$"] }],
        "results": [
            { "pattern": "^ok (?<name>.+)$", "status": "passed" },
            { "pattern": "^not ok (?<name>.+?)(?:: (?<message>.*))?$", "status": "failed" }
        ]
    });
    Rules::read(&payload, true, true).expect("rules")
}

const TEXT: &str = "# toy\ntest \"adds (two)\" {\n  1\n}\ntest \"other\" {\n}\n";

fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("temp");
    let inner = dir.path().join("inner/tests");
    std::fs::create_dir_all(&inner).expect("folder");
    std::fs::write(dir.path().join("inner/toy.json"), "{}").expect("write");
    std::fs::write(dir.path().join("inner/toy"), "").expect("write");
    std::fs::write(inner.join("a.toy"), TEXT).expect("write");
    dir
}

#[test]
fn lines_and_files_are_found_by_their_patterns() {
    let dir = project();
    let file = dir.path().join("inner/tests/a.toy");
    let ask = |method: &str, line: usize, text: &str| {
        let params = json!({ "project": dir.path(), "path": file, "text": text, "line": line });
        rules().answer(method, &params).expect("answer")
    };
    let places = ask(PLACES, 0, TEXT);
    assert_eq!(places["places"][0]["line"], 1);
    assert_eq!(places["places"][0]["name"], "adds (two)");
    assert_eq!(places["places"][1]["location"]["file"], "inner/tests/a.toy");
    let one = ask(PRODUCE, 4, TEXT);
    assert_eq!(
        one["options"],
        json!({ "file": "inner/tests/a.toy", "place": "other" })
    );
    let all = ask(PRODUCE, 0, TEXT);
    assert_eq!(
        all,
        json!({ "name": "a.toy", "options": { "file": "inner/tests/a.toy" } })
    );
    assert_eq!(ask(PRODUCE, 0, "no tests\n"), Value::Null);

    let folder =
        json!({ "project": dir.path(), "path": dir.path().join("inner"), "files": [file] });
    let folder = rules().answer(FOLDER_TESTS, &folder).expect("answer");
    assert_eq!(
        folder,
        json!({ "name": "inner", "options": { "folder": "inner" } })
    );
}

#[test]
fn a_command_is_filled_in_and_run_where_the_language_wants_it() {
    let dir = project();
    let launch = |options: Value, tests: Value| {
        let configuration = json!({ "options": options });
        let params =
            json!({ "project": dir.path(), "configuration": configuration, "tests": tests });
        rules().answer(LAUNCH, &params)
    };
    let file = "inner/tests/a.toy";
    let one = launch(
        json!({ "file": file, "place": "adds (two)", "arguments": ["-v"] }),
        json!([]),
    );
    let one = one.expect("launch");
    let path = Path::new("tests").join("a.toy").display().to_string();
    let only = "^adds \\(two\\)$";
    assert_eq!(
        one["args"],
        json!(["test", format!("{path}:2"), "--only", only, "-v"])
    );
    assert_eq!(one["cwd"], json!(dir.path().join("inner")));
    assert_eq!(one["env"]["TOY_FILE"], json!(dir.path().join(file)));
    // The one that failed alone, and a whole folder.
    let again = launch(json!({ "file": file }), json!(["other"])).expect("launch");
    assert_eq!(again["args"][1], format!("{path}:5"));
    let folder = launch(json!({ "folder": "inner" }), json!([])).expect("launch");
    assert_eq!(folder["args"], json!(["test", "."]));

    let code = |options: Value| {
        launch(options, json!([]))
            .expect_err("refused")
            .code()
            .to_string()
    };
    assert_eq!(
        code(json!({ "file": file, "place": "gone" })),
        "run.rules.place-missing"
    );
    assert_eq!(code(json!({ "file": "b.toy" })), "run.rules.file-missing");
    std::fs::remove_file(dir.path().join("inner/toy")).expect("remove");
    assert_eq!(code(json!({ "file": file })), "run.rules.program-missing");
}

#[test]
fn results_are_read_from_the_output() {
    let read = |line: &str| -> Vec<Value> {
        let events = rules().events_of(line, Some("a.toy"));
        let parsed = events
            .iter()
            .map(|e| serde_json::from_str(e).expect("event"));
        parsed.collect()
    };
    assert!(read("compiling").is_empty());
    let passed = read("\u{1b}[32mok other\u{1b}[0m\n");
    assert_eq!(
        passed[0]["location"],
        json!({ "file": "a.toy", "name": "other" })
    );
    assert_eq!(passed[1]["status"], "passed");
    assert_eq!(read("not ok other: 1 is not 2")[1]["message"], "1 is not 2");
}

#[test]
fn rules_that_cannot_work_are_refused() {
    let refused = |payload: Value| Rules::read(&payload, true, false).expect_err("refused");
    assert_eq!(refused(json!({})), "rules need file or lines");
    let unknown = refused(json!({ "file": ["toy", "{nmae}"] }));
    assert_eq!(unknown, "nothing is called {nmae} here");
    let nameless = refused(json!({ "lines": [{ "pattern": "^x", "command": ["toy"] }] }));
    assert_eq!(nameless, "a line's pattern needs a group named name");
}
