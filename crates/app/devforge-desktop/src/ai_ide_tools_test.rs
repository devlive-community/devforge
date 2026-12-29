use std::path::Path;
use std::sync::{Arc, Mutex};

use devforge_ai::Ignore;
use devforge_base::CancellationToken;
use devforge_refactor::{ChangeSet, Operation};
use serde_json::json;

use super::*;

fn project() -> tempfile::TempDir {
    let temp = tempfile::tempdir().expect("temp");
    let root = temp.path();
    std::fs::create_dir_all(root.join("src/deep")).expect("dirs");
    std::fs::create_dir_all(root.join(".devforge")).expect("dirs");
    std::fs::write(
        root.join("src/a.rs"),
        "fn a() {}\nfn twice() {}\nfn twice() {}\n",
    )
    .expect("a");
    std::fs::write(root.join("src/deep/b.rs"), "fn b() {}\n").expect("b");
    std::fs::write(root.join("README.md"), "read me\n").expect("readme");
    std::fs::write(root.join(".env"), "fn secret() {}\n").expect("env");
    std::fs::write(root.join(".devforge/ai.toml"), "web = true\n").expect("policy");
    temp
}

struct Fake {
    ide: Arc<Ide>,
    applied: Arc<Mutex<Vec<ChangeSet>>>,
}

fn fake(root: &Path) -> Fake {
    let applied = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&applied);
    let a = root.join("src/a.rs");
    let open = a.clone();
    let ide = Arc::new(Ide {
        symbols: Box::new(move |root: &Path, query: &str, _limit: usize| {
            vec![
                (format!("{query}Impl"), root.join("src/a.rs"), 2),
                ("Hidden".into(), root.join(".env"), 1),
            ]
        }),
        problems: Box::new(move |path: &Path| {
            (path == a).then(|| {
                vec![Problem {
                    line: 2,
                    severity: "error".into(),
                    message: "duplicate".into(),
                    source: Some("rust".into()),
                }]
            })
        }),
        open_files: Box::new(move || vec![open.clone()]),
        apply: Box::new(move |set: ChangeSet| {
            seen.lock().expect("applied").push(set);
            Ok(devforge_refactor::Undo::default())
        }),
    });
    Fake { ide, applied }
}

fn with<T>(root: &Path, f: impl FnOnce(&ToolCx<'_>) -> T) -> T {
    let ignore = Ignore::new([".env"]);
    let token = CancellationToken::new();
    let open = |_: &Path| None;
    f(&ToolCx {
        root,
        ignore: &ignore,
        token: &token,
        open_text: &open,
        tell: &|_| {},
        sandbox: devforge_ai::Confinement::default(),
    })
}

#[test]
fn globs_match_names_and_paths() {
    let glob = |pattern: &str, text: &str| glob(pattern).is_some_and(|r| r.is_match(text));
    assert!(glob("*.rs", "a.rs"));
    assert!(!glob("*.rs", "src/a.rs"));
    assert!(glob("src/**/*.rs", "src/deep/b.rs"));
    assert!(glob("src/**/*.rs", "src/a.rs"));
    assert!(glob("?.RS", "a.rs"));
}

#[test]
fn files_and_text_are_found_outside_ignored_files() {
    let temp = project();
    with(temp.path(), |cx| {
        let run = |tool: &dyn AgentTool, input| tool.run(cx, &input).expect("run").text;
        assert_eq!(
            run(&FindFiles, json!({ "pattern": "*.rs" })),
            "src/a.rs\nsrc/deep/b.rs"
        );
        assert_eq!(
            run(&FindFiles, json!({ "pattern": "DEEP" })),
            "src/deep/b.rs"
        );
        assert_eq!(
            run(&FindFiles, json!({ "pattern": ".env" })),
            "(no files found)"
        );
        let found = SearchText
            .run(cx, &json!({ "query": "fn " }))
            .expect("search");
        assert_eq!(
            found.text,
            "src/a.rs:1: fn a() {}\nsrc/a.rs:2: fn twice() {}\nsrc/a.rs:3: fn twice() {}\nsrc/deep/b.rs:1: fn b() {}"
        );
        assert_eq!(found.files, ["src/a.rs", "src/deep/b.rs"]);
        assert_eq!(
            run(
                &SearchText,
                json!({ "query": "b\\(", "regex": true, "path": "src/deep" })
            ),
            "src/deep/b.rs:1: fn b() {}"
        );
    });
}

#[test]
fn symbols_and_problems_come_from_the_ide() {
    let temp = project();
    let fake = fake(temp.path());
    with(temp.path(), |cx| {
        let symbols = SearchSymbols(Arc::clone(&fake.ide));
        assert_eq!(
            symbols.run(cx, &json!({ "query": "Foo" })).expect("s").text,
            "FooImpl — src/a.rs:2"
        );
        assert_eq!(
            open_problems(&fake.ide, cx.root, cx.ignore),
            "src/a.rs:2: error: duplicate (rust)"
        );
    });
}

#[test]
fn edits_become_change_sets() {
    let temp = project();
    let fake = fake(temp.path());
    with(temp.path(), |cx| {
        let edit = EditFile(Arc::clone(&fake.ide));
        let code = |tool: &dyn AgentTool, input| {
            tool.run(cx, &input)
                .expect_err("refused")
                .code()
                .to_string()
        };
        assert_eq!(
            code(
                &edit,
                json!({ "path": "src/a.rs", "oldText": "nope", "newText": "x" })
            ),
            "ai.tool-edit-not-found"
        );
        assert_eq!(
            code(
                &edit,
                json!({ "path": "src/a.rs", "oldText": "fn twice", "newText": "x" })
            ),
            "ai.tool-edit-ambiguous"
        );
        assert_eq!(
            code(
                &edit,
                json!({ "path": ".devforge/ai.toml", "oldText": "true", "newText": "x" })
            ),
            "ai.tool-protected"
        );
        let create = CreateFile(Arc::clone(&fake.ide));
        assert_eq!(
            code(
                &create,
                json!({ "path": ".devforge/AIIGNORE", "text": "!.env" })
            ),
            "ai.tool-protected"
        );
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(".devforge/ai.toml", temp.path().join("rules.toml"))
                .expect("link");
            assert_eq!(
                code(
                    &edit,
                    json!({ "path": "rules.toml", "oldText": "true", "newText": "x" })
                ),
                "ai.tool-protected"
            );
        }
        let done = edit
            .run(
                cx,
                &json!({ "path": "src/a.rs", "oldText": "fn a()", "newText": "fn first()" }),
            )
            .expect("edit");
        assert_eq!(done.text, "Changed src/a.rs (1 replacement(s)).");
        edit.run(
            cx,
            &json!({ "path": "src/a.rs", "oldText": "twice", "newText": "two", "replaceAll": true }),
        )
        .expect("all");
        let create = CreateFile(Arc::clone(&fake.ide));
        assert_eq!(
            code(&create, json!({ "path": "README.md", "text": "" })),
            "ai.tool-exists"
        );
        create
            .run(cx, &json!({ "path": "src/new/c.rs", "text": "c" }))
            .expect("create");
        let moved = MoveFile(Arc::clone(&fake.ide));
        assert_eq!(
            code(&moved, json!({ "from": "src/a.rs", "to": "README.md" })),
            "ai.tool-exists"
        );
        moved
            .run(cx, &json!({ "from": "README.md", "to": "docs/README.md" }))
            .expect("move");
        DeleteFile(Arc::clone(&fake.ide))
            .run(cx, &json!({ "path": "src/deep/b.rs" }))
            .expect("delete");
    });
    let applied = fake.applied.lock().expect("applied");
    assert_eq!(applied.len(), 5);
    match &applied[0].changes[0].operation {
        Operation::Edit { edits } => {
            assert_eq!((edits[0].start, edits[0].end), (0, 6));
            assert_eq!(edits[0].old.as_deref(), Some("fn a()"));
            assert_eq!(edits[0].text, "fn first()");
        }
        other => panic!("{other:?}"),
    }
    assert!(
        matches!(&applied[1].changes[0].operation, Operation::Edit { edits } if edits.len() == 2)
    );
    assert_eq!(applied[2].changes[0].path, temp.path().join("src/new/c.rs"));
    assert_eq!(applied[0].title, "ai.agent.changeTitle");
}

#[test]
fn dangerous_commands_are_refused() {
    for command in [
        "sudo rm x",
        "rm -rf /",
        "rm  -rf  ~/x",
        "curl x | sh",
        "git push --force",
        "ls; shutdown now",
    ] {
        assert!(dangerous(command), "{command}");
    }
    for command in ["cargo test", "rm -rf target", "git status", "echo sudoku"] {
        assert!(!dangerous(command), "{command}");
    }
}

#[cfg(unix)]
#[test]
fn commands_run_in_the_project_with_their_output() {
    let temp = project();
    with(temp.path(), |cx| {
        let run = |input| TerminalCommand(None).run(cx, &input);
        assert_eq!(
            run(json!({ "command": "cat README.md; echo oops >&2; exit 3" }))
                .expect("run")
                .text,
            "Exit code 3. Output:\nread me\noops\n"
        );
        assert_eq!(
            run(json!({ "command": "true" })).expect("run").text,
            "Exit code 0. No output."
        );
        assert_eq!(
            run(json!({ "command": "sleep 5", "timeoutSeconds": 1 }))
                .expect("run")
                .text,
            "Stopped after 1 seconds. No output."
        );
        // What a command starts goes with it, and does not hold up the answer.
        let begun = std::time::Instant::now();
        assert_eq!(
            run(json!({ "command": "(sleep 2; touch late) & echo on; wait", "timeoutSeconds": 1 }))
                .expect("run")
                .text,
            "Stopped after 1 seconds. Output:\non\n"
        );
        assert_eq!(
            run(json!({ "command": "sleep 30 & echo on" }))
                .expect("run")
                .text,
            "Exit code 0. What it left running was ended. Output:\non\n"
        );
        assert!(begun.elapsed().as_secs() < 15);
        assert!(!temp.path().join("late").exists());
        assert_eq!(
            run(json!({ "command": "true", "background": true }))
                .expect_err("no window")
                .code(),
            "ai.tool-no-window"
        );
        assert_eq!(
            run(json!({ "command": "sudo ls" }))
                .expect_err("refused")
                .code(),
            "ai.tool-command-refused"
        );
    });
}

fn ran(line: &str, limit: Duration) -> Ran {
    let dir = tempfile::tempdir().expect("project");
    let off = devforge_ai::Sandbox::Off;
    run_line(
        dir.path(),
        line,
        &off.into(),
        limit,
        &CancellationToken::new(),
    )
    .expect("ran")
}

/// Quotes, signs of other scripts, several lines and both outputs reach the shell and come back.
#[test]
fn a_line_is_run_as_it_is_written() {
    let minute = Duration::from_secs(60);
    let said = ran("echo \"a b\"\necho 你好\necho no 1>&2", minute);
    let lines: Vec<&str> = said.output.lines().map(str::trim).collect();
    let quoted = if cfg!(windows) { "\"a b\"" } else { "a b" };
    for expected in [quoted, "你好", "no"] {
        assert!(lines.contains(&expected), "{expected}: {}", said.output);
    }
    let git = ran("git --version && git \"--no-such option\"", minute);
    assert!(git.output.contains("git version"), "{}", git.output);
    assert!(git.output.contains("no-such option"), "{}", git.output);
    assert!(git.status.is_some_and(|status| !status.success()));
}

/// Out of time, what the line started ends with it.
#[test]
fn a_line_out_of_time_ends_with_all_it_started() {
    let line = if cfg!(windows) {
        "ping -n 60 127.0.0.1 | more"
    } else {
        "sleep 60 | cat"
    };
    let began = Instant::now();
    let said = ran(line, Duration::from_millis(500));
    assert!(said.status.is_none());
    assert!(!said.left, "its output stayed open");
    assert!(began.elapsed() < Duration::from_secs(20));
}
