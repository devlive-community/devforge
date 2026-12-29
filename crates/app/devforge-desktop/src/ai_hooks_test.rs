use serde_json::json;

use super::*;

fn hook(command: &str, files: &str) -> Hook {
    Hook {
        when: When::Changed,
        command: command.into(),
        files: files.into(),
        tools: String::new(),
    }
}

fn before(command: &str, tools: &str, files: &str) -> Hook {
    Hook {
        when: When::Before,
        tools: tools.into(),
        ..hook(command, files)
    }
}

fn call(name: &str, risk: Risk, input: Value) -> Call {
    Call {
        id: "c".into(),
        name: name.into(),
        input,
        risk,
    }
}

#[test]
fn a_check_is_for_the_tools_and_files_it_names() {
    let temp = tempfile::tempdir().expect("temp");
    let root = temp.path();
    std::fs::create_dir(root.join("db")).expect("folder");
    let edit = |path: &str| call("edit_file", Risk::Edit, json!({ "path": path }));
    let looks =
        |tools: &str, files: &str, call: &Call| looked_at(&[before("x", tools, files)], root, call);
    assert!(looks("", "", &edit("a.rs")));
    assert!(!looks(
        "",
        "",
        &call("read_file", Risk::Read, json!({ "path": "a.rs" }))
    ));
    assert!(looks(
        "read_*",
        "",
        &call("read_file", Risk::Read, json!({ "path": "a.rs" }))
    ));
    assert!(looks(
        "mcp__*",
        "",
        &call("mcp__git__push", Risk::Execute, json!({}))
    ));
    assert!(!looks("mcp__*", "", &edit("a.rs")));
    // However the file is written.
    for path in ["db/a.sql", "./db/a.sql", "db/../db/a.sql"] {
        assert!(looks("", "db/", &edit(path)), "{path}");
    }
    assert!(!looks("", "db/", &edit("web/a.sql")));
    let many = call(
        "change",
        Risk::Edit,
        json!({ "changes": [{ "path": "x" }, { "path": "db/b" }] }),
    );
    assert!(looks("", "db/", &many));
    // What it writes is no file.
    let text = call(
        "write_file",
        Risk::Edit,
        json!({ "path": "x", "text": "db/a" }),
    );
    assert!(!looks("", "db/", &text));
    assert!(!looked_at(&[hook("x", "")], root, &edit("a.rs")));
}

#[cfg(unix)]
#[test]
fn a_check_lets_go_on_blocks_or_has_the_user_asked() {
    let temp = tempfile::tempdir().expect("temp");
    let token = CancellationToken::new();
    let edit = call(
        "edit_file",
        Risk::Edit,
        json!({ "path": "a b.rs", "newText": "secret" }),
    );
    let check = |commands: &[&str]| {
        let hooks: Vec<Hook> = commands.iter().map(|c| before(c, "", "")).collect();
        let told = std::cell::RefCell::new(Vec::new());
        let tell = |step: &Value| told.borrow_mut().push(step.clone());
        let result = check(&hooks, temp.path(), &edit, &token, &tell);
        (result, told.into_inner())
    };
    assert_eq!(check(&["true"]), (Check::Pass, Vec::new()));
    // It reads the call.
    let (result, told) = check(&["grep -q secret && echo no secrets {files} && exit 2"]);
    let Check::Block(reason) = result else {
        panic!("{result:?}")
    };
    assert!(reason.ends_with("no secrets ./a b.rs"), "{reason}");
    assert_eq!(told[0]["blocked"], true);
    // One that fails otherwise does not let it pass, nor does one that is not there.
    for broken in ["exit 1", "no-such-program-here", "kill -9 $$"] {
        let (result, told) = check(&[broken]);
        assert_eq!(result, Check::Ask, "{broken}");
        assert_eq!(told[0]["blocked"], false);
    }
    // The strictest counts, whatever the order.
    assert!(matches!(
        check(&["exit 1", "exit 2", "true"]).0,
        Check::Block(_)
    ));
    assert_eq!(check(&["exit 1", "true"]).0, Check::Ask);
}

#[test]
fn hooks_are_read_from_the_setting() {
    let setting = json!([
        { "when": "changed", "command": "fmt {files}", "files": "*.rs" },
        { "when": "done", "command": "  " },
        { "when": "never", "command": "x" },
        { "when": "done", "command": "test" },
    ]);
    let found = hooks(Some(&setting));
    assert_eq!(found.len(), 2);
    assert_eq!(found[0], hook("fmt {files}", "*.rs"));
    assert_eq!(found[1].when, When::Done);
    assert!(hooks(None).is_empty());
}

#[test]
fn a_hook_is_for_the_files_it_names() {
    let files: Vec<String> = ["a.rs", "web/b.ts", "c.md"].map(String::from).to_vec();
    let of = |patterns: &str| -> Vec<String> {
        hook("x", patterns)
            .of(&files)
            .into_iter()
            .cloned()
            .collect()
    };
    assert_eq!(of("*.rs web/"), ["a.rs", "web/b.ts"]);
    assert_eq!(of(" "), files);
    assert!(of("*.java").is_empty());
}

#[cfg(unix)]
#[test]
fn file_names_are_words_whatever_they_hold() {
    let temp = tempfile::tempdir().expect("temp");
    let token = CancellationToken::new();
    let names = ["a b.txt", "$(touch made)", "it's;touch made", "-n"].map(String::from);
    let files: Vec<&String> = names.iter().collect();
    let run = |command: &str| hook(command, "").run(temp.path(), &files, &token);
    assert_eq!(run("printf '%s\\n' {files} > told"), None);
    let told = std::fs::read_to_string(temp.path().join("told")).expect("told");
    assert_eq!(
        told,
        "./a b.txt\n./$(touch made)\n./it's;touch made\n./-n\n"
    );
    assert!(!temp.path().join("made").exists());
    let failed = run("echo bad; exit 3").expect("failed");
    assert_eq!(failed, "echo bad; exit 3\nExit code 3. Output:\nbad\n");
}
