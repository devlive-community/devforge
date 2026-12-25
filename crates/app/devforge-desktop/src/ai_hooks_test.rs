use serde_json::json;

use super::*;

fn hook(command: &str, files: &str) -> Hook {
    Hook {
        when: When::Changed,
        command: command.into(),
        files: files.into(),
    }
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
