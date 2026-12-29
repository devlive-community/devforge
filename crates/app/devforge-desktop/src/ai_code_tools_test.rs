use std::sync::Mutex;

use devforge_ai::Ignore;
use devforge_refactor::Undo;

use super::*;
use crate::ai_ide_tools::Ide;

#[derive(Default)]
pub(crate) struct Seen {
    pub(crate) asked: Vec<(PathBuf, usize, Question)>,
    pub(crate) applied: Vec<devforge_refactor::ChangeSet>,
    started: Vec<(Start, Duration)>,
}

pub(crate) struct Fake {
    pub(crate) temp: tempfile::TempDir,
    pub(crate) seen: Arc<Mutex<Seen>>,
    code: Arc<Code>,
    /// What tools that write files themselves applied.
    pub(crate) written: Arc<Mutex<Vec<devforge_refactor::ChangeSet>>>,
}

pub(crate) const MAIN: &str = "fn twice() {}\nfn main() {\n    twice();\n    twice_more();\n}\n";

/// Tools whose IDE answers questions with `found` and runs with `report`.
pub(crate) fn fake(found: impl Fn(&Path) -> Value + Send + Sync + 'static, report: Report) -> Fake {
    let temp = tempfile::tempdir().expect("temp");
    std::fs::write(temp.path().join("main.rs"), MAIN).expect("main");
    std::fs::write(temp.path().join(".env"), "KEY=1\n").expect("env");
    std::fs::create_dir(temp.path().join(".devforge")).expect("folder");
    let seen = Arc::new(Mutex::new(Seen::default()));
    let (asked, started, applied) = (Arc::clone(&seen), Arc::clone(&seen), Arc::clone(&seen));
    let again = report.clone();
    let code = Arc::new(Code {
        ask: Box::new(move |root, file, offset, question, _| {
            asked
                .lock()
                .expect("seen")
                .asked
                .push((file.to_path_buf(), offset, question.clone()));
            Ok(found(root))
        }),
        run: Box::new(move |_, start, limit, _| {
            started
                .lock()
                .expect("seen")
                .started
                .push((start.clone(), limit));
            Ok(report.clone())
        }),
        configurations: Box::new(|_| vec![("App".into(), "sample/app".into())]),
        report: Box::new(move |_, _| Ok(again.clone())),
        stop: Box::new(|_, _| Ok(())),
        check: Box::new(|_, file, _, _| {
            Ok(file.ends_with("main.rs").then(|| {
                ["error", "warning"]
                    .map(|severity| Problem {
                        line: 3,
                        severity: severity.into(),
                        message: "wrong".into(),
                        source: None,
                    })
                    .into()
            }))
        }),
        apply: Box::new(move |set| {
            applied.lock().expect("seen").applied.push(set);
            Ok(Undo::default())
        }),
        format: Box::new(|file, text| {
            if file.ends_with(".gitignore") {
                return Err(Error::new("ai.tool-no-formatter"));
            }
            assert!(!text.contains('\r'), "{text:?}");
            Ok(Some(text.replace("  ", " ")))
        }),
    });
    let written = Arc::default();
    Fake {
        temp,
        seen,
        code,
        written,
    }
}

impl Fake {
    pub(crate) fn run(&self, name: &str, value: Value) -> Result<ToolAnswer> {
        let written = Arc::clone(&self.written);
        let ide = Arc::new(Ide {
            symbols: Box::new(|_, _, _| Vec::new()),
            problems: Box::new(|_| None),
            open_files: Box::new(Vec::new),
            apply: Box::new(move |set| {
                written.lock().expect("written").push(set);
                Ok(Undo::default())
            }),
        });
        let tool = tools(&self.code, &ide)
            .into_iter()
            .find(|tool| tool.spec().def.name == name)
            .expect("a tool");
        let problems = devforge_ai::schema::problems(&tool.spec().def.input_schema, &value);
        assert!(problems.is_empty(), "{problems:?}");
        self.with(|cx| tool.run(cx, &value))
    }

    fn with<T>(&self, act: impl FnOnce(&ToolCx<'_>) -> T) -> T {
        let ignore = Ignore::new([".env"]);
        act(&ToolCx {
            root: self.temp.path(),
            ignore: &ignore,
            token: &CancellationToken::new(),
            open_text: &|_: &Path| None,
            tell: &|_| {},
            sandbox: devforge_ai::Confinement::default(),
        })
    }
}

fn target(path: &Path, line: usize) -> Value {
    json!({ "path": path, "range": { "start": { "line": line, "character": 0 } } })
}

#[test]
fn a_name_is_found_as_a_whole_word_nearest_to_its_line() {
    assert_eq!(find_symbol(MAIN, "twice", None), Some(3));
    let used = MAIN.find("twice();").expect("used");
    assert_eq!(find_symbol(MAIN, "twice", Some(3)), Some(used));
    assert_eq!(find_symbol(MAIN, "twice", Some(4)), Some(used));
    assert_eq!(find_symbol(MAIN, "twic", None), None);
    assert_eq!(find_symbol("数据 = 数", "数", None), Some("数据 = ".len()));
}

#[test]
fn usages_are_told_by_line_and_those_of_kept_files_left_out() {
    let fake = fake(
        |root| {
            let mut first = target(&root.join("main.rs"), 2);
            first["preview"] = json!("    twice();");
            json!([first, target(&root.join(".env"), 0)])
        },
        Report::default(),
    );
    let answer = fake
        .run(
            "find_usages",
            json!({ "path": "main.rs", "symbol": "twice", "line": 3 }),
        )
        .expect("usages");
    assert_eq!(answer.text, "main.rs:3: twice();");
    assert_eq!(answer.files, ["main.rs"]);
    let seen = fake.seen.lock().expect("seen");
    let used = MAIN.find("twice();").expect("used");
    assert_eq!(seen.asked[0].1, used);
    assert_eq!(seen.asked[0].2, Question::Usages);
}

#[test]
fn a_name_that_is_not_there_is_said_so() {
    let fake = fake(|_| json!([]), Report::default());
    let error = fake
        .run(
            "find_usages",
            json!({ "path": "main.rs", "symbol": "other" }),
        )
        .expect_err("no such name");
    assert_eq!(error.code(), "ai.tool-symbol-not-found");
}

#[test]
fn a_hierarchy_tells_each_caller_with_its_calls() {
    let fake = fake(
        |root| {
            let main = root.join("main.rs");
            json!([{
                "item": { "name": "twice" },
                "under": [{
                    "name": "main",
                    "detail": "sample",
                    "target": target(&main, 1),
                    "calls": [target(&main, 2)]
                }]
            }])
        },
        Report::default(),
    );
    let answer = fake
        .run(
            "show_hierarchy",
            json!({ "path": "main.rs", "symbol": "twice", "direction": "callers" }),
        )
        .expect("callers");
    assert_eq!(
        answer.text,
        "twice:\n  main (sample) main.rs:2; calls at main.rs:3"
    );
}

pub(crate) fn edits(path: &Path, conflicts: Value) -> Value {
    json!({ "plugin": null, "changeSet": {
        "title": "t",
        "changes": [{ "path": path, "kind": "edit",
            "edits": [{ "start": 3, "end": 8, "old": "twice", "text": "again" }] }],
        "conflicts": conflicts
    } })
}

const RENAME: &str = r#"{"path":"main.rs","symbol":"twice","action":"rename","newName":"again"}"#;

fn rename() -> Value {
    serde_json::from_str(RENAME).expect("json")
}

#[test]
fn a_rename_is_applied_as_one_change_set() {
    let fake = fake(
        |root| edits(&root.join("main.rs"), json!([])),
        Report::default(),
    );
    let answer = fake.run("refactor_symbol", rename()).expect("renamed");
    assert_eq!(answer.text, "Changed 1 file(s):\nmain.rs");
    assert!(answer.undo.is_some());
    let seen = fake.seen.lock().expect("seen");
    assert_eq!(seen.asked[0].2, Question::Rename("again".into()));
    assert_eq!(seen.applied.len(), 1);
}

#[test]
fn a_refactoring_keeps_to_the_project_and_its_open_files() {
    type Found = fn(&Path) -> Value;
    let cases: [(Found, &str); 5] = [
        (
            |_| edits(Path::new("/elsewhere/a.rs"), json!([])),
            "ai.tool-path-outside",
        ),
        (
            |root| edits(&root.join(".env"), json!([])),
            "ai.policy-blocked",
        ),
        (
            |root| edits(&root.join(".devforge/ai.toml"), json!([])),
            "ai.tool-protected",
        ),
        (
            |root| {
                let taken = json!([{ "severity": "error", "key": "taken" }]);
                edits(&root.join("main.rs"), taken)
            },
            "ai.tool-refactor-refused",
        ),
        (|_| Value::Null, "ai.tool-refactor-unsupported"),
    ];
    for (found, code) in cases {
        let fake = fake(found, Report::default());
        let error = fake.run("refactor_symbol", rename()).expect_err(code);
        assert_eq!(error.code(), code);
        assert!(fake.seen.lock().expect("seen").applied.is_empty(), "{code}");
    }
}

#[test]
fn a_warning_stops_a_deletion_but_only_goes_with_a_rename() {
    let found = |root: &Path| {
        let used = json!([{ "severity": "warning", "key": "used" }]);
        edits(&root.join("main.rs"), used)
    };
    let fake = fake(found, Report::default());
    let answer = fake.run("refactor_symbol", rename()).expect("renamed");
    assert!(answer.text.contains("To look at:"), "{}", answer.text);
    let error = fake
        .run(
            "refactor_symbol",
            json!({ "path": "main.rs", "symbol": "twice", "action": "safeDelete" }),
        )
        .expect_err("used");
    assert_eq!(error.code(), "ai.tool-refactor-refused");
}

fn node(id: &str, parent: Option<&str>, kind: Kind, status: Status) -> Node {
    Node {
        id: id.into(),
        parent: parent.map(str::to_string),
        name: id.into(),
        kind,
        status,
        millis: None,
        message: (status == Status::Failed).then(|| "expected 1".to_string()),
        trace: None,
        expected: None,
        actual: None,
        location: None,
    }
}

#[test]
fn tests_run_at_their_line_and_the_failed_ones_are_told() {
    let fake = fake(
        |_| Value::Null,
        Report {
            exit_code: Some(1),
            output: "\u{1b}[31mred\u{1b}[0m\r\n".into(),
            tests: vec![
                node("Suite", None, Kind::Suite, Status::Passed),
                node("good", Some("Suite"), Kind::Test, Status::Passed),
                node("bad", Some("Suite"), Kind::Test, Status::Failed),
            ],
            ..Report::default()
        },
    );
    let answer = fake
        .run("run_tests", json!({ "path": "main.rs", "test": "main" }))
        .expect("ran");
    assert_eq!(
        answer.text,
        "Exit code 1.\nTests: 1 passed, 1 failed, 0 skipped, 0 not finished.\n\
         Failed: Suite > bad\n  expected 1\nOutput:\nred"
    );
    let seen = fake.seen.lock().expect("seen");
    let (Start::Tests { line, .. }, limit) = &seen.started[0] else {
        panic!("not tests: {:?}", seen.started);
    };
    assert_eq!(*line, Some(1));
    assert_eq!(limit.as_secs(), RUN_DEFAULT_SECONDS);
}

#[test]
fn a_program_left_running_is_named_with_its_run() {
    let fake = fake(
        |_| Value::Null,
        Report {
            id: 7,
            name: "App".into(),
            running: true,
            ..Report::default()
        },
    );
    let answer = fake
        .run(
            "run_configuration",
            json!({ "name": "App", "timeoutSeconds": 2 }),
        )
        .expect("ran");
    assert!(answer.text.starts_with("\"App\" still runs (run 7)"));
    let listed = fake.run("list_run_configurations", json!({}));
    assert_eq!(listed.expect("listed").text, "App (sample/app)");
}

#[test]
fn only_errors_of_changed_files_are_told_after_a_change() {
    let fake = fake(|_| Value::Null, Report::default());
    let root = fake.temp.path().to_path_buf();
    let files = [
        root.join("main.rs"),
        root.join(".env"),
        root.join("gone.rs"),
    ];
    let errors = fake.with(|cx| errors_in(&fake.code, cx, &files));
    assert_eq!(errors, ["main.rs:3: error: wrong"]);
    let all = fake.run("get_diagnostics", json!({ "path": "main.rs" }));
    assert_eq!(all.expect("told").text.lines().count(), 2);
}
