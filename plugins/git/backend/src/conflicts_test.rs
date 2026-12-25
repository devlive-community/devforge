use std::path::Path;

use super::*;
use crate::ops::{CommitArgs, commit};

/// Runs git as a fixed author; the output, or panics.
fn run(git: &Git, root: &Path, args: &[&str]) -> String {
    let mut all = vec![
        "-c",
        "user.name=Ann",
        "-c",
        "user.email=a@example.com",
        "-c",
        "commit.gpgsign=false",
        "-c",
        "core.editor=:",
    ];
    all.extend_from_slice(args);
    String::from_utf8(git.run(root, &all, None).expect("git")).expect("utf-8")
}

/// Tries git as a fixed author; whether it succeeded.
fn attempt(git: &Git, root: &Path, args: &[&str]) -> bool {
    let mut all = vec![
        "-c",
        "user.name=Ann",
        "-c",
        "user.email=a@example.com",
        "-c",
        "commit.gpgsign=false",
    ];
    all.extend_from_slice(args);
    git.run(root, &all, None).is_ok()
}

/// A repository where `main` and `topic` changed `f.txt`'s second line differently.
fn diverged(git: &Git, root: &Path) {
    run(git, root, &["init", "-q", "-b", "main"]);
    run(git, root, &["config", "user.name", "Ann"]);
    run(git, root, &["config", "user.email", "a@example.com"]);
    std::fs::write(root.join("f.txt"), "one\ntwo\nthree\n").expect("f");
    std::fs::write(root.join("g.txt"), "g\n").expect("g");
    run(git, root, &["add", "-A"]);
    run(git, root, &["commit", "-q", "-m", "base"]);
    run(git, root, &["switch", "-q", "-c", "topic"]);
    std::fs::write(root.join("f.txt"), "one\nTOPIC\nthree\n").expect("f");
    run(git, root, &["commit", "-q", "-am", "topic"]);
    run(git, root, &["switch", "-q", "main"]);
    std::fs::write(root.join("f.txt"), "one\nMAIN\nthree\n").expect("f");
    run(git, root, &["commit", "-q", "-am", "main"]);
}

fn message(text: &str) -> CommitArgs {
    CommitArgs {
        message: text.into(),
        paths: Vec::new(),
        amend: false,
        issue: None,
    }
}

#[test]
fn a_merge_conflict_is_resolved_with_merged_text_and_committed() {
    let Ok(git) = Git::located() else {
        return;
    };
    let temp = tempfile::tempdir().expect("temp");
    let root = temp.path();
    diverged(&git, root);
    assert_eq!(operation(&git, root).expect("operation"), None);
    assert!(!attempt(&git, root, &["merge", "topic"]));
    assert_eq!(
        operation(&git, root).expect("operation"),
        Some(Operation::Merge)
    );
    let shown = sides(&git, root, "f.txt").expect("sides");
    assert_eq!(shown["base"], "one\ntwo\nthree\n");
    assert_eq!(shown["ours"], "one\nMAIN\nthree\n");
    assert_eq!(shown["theirs"], "one\nTOPIC\nthree\n");
    assert_eq!(shown["oursName"], "main");
    assert_eq!(shown["theirsName"], "topic");
    assert_eq!(shown["operation"], "merge");
    assert_eq!(
        sides(&git, root, "g.txt")
            .expect_err("not conflicted")
            .code(),
        "git.not-conflicted"
    );
    // Committing while a file is still conflicted fails.
    let scratch = temp.path().join(".scratch");
    assert_eq!(
        commit(&git, root, &message("Merge topic"), &scratch)
            .expect_err("conflict")
            .code(),
        "git.conflict"
    );
    resolve(&git, root, "f.txt", "one\nMAIN\nTOPIC\nthree\n").expect("resolve");
    // The commit takes the whole merge, no file chosen.
    let made = commit(&git, root, &message("Merge topic"), &scratch).expect("commit");
    assert_eq!(made["summary"], "Merge topic");
    assert_eq!(operation(&git, root).expect("operation"), None);
    let parents = run(&git, root, &["log", "-1", "--format=%P"]);
    assert_eq!(parents.split_whitespace().count(), 2);
    assert_eq!(
        std::fs::read_to_string(root.join("f.txt")).expect("f"),
        "one\nMAIN\nTOPIC\nthree\n"
    );
}

#[test]
fn a_side_is_taken_and_a_merge_aborted() {
    let Ok(git) = Git::located() else {
        return;
    };
    let temp = tempfile::tempdir().expect("temp");
    let root = temp.path();
    diverged(&git, root);
    assert!(!attempt(&git, root, &["merge", "topic"]));
    accept(&git, root, &["f.txt".to_string()], Side::Theirs).expect("theirs");
    assert_eq!(
        std::fs::read_to_string(root.join("f.txt")).expect("f"),
        "one\nTOPIC\nthree\n"
    );
    assert!(run(&git, root, &["diff", "--name-only", "--diff-filter=U"]).is_empty());
    abort(&git, root).expect("abort");
    assert_eq!(operation(&git, root).expect("operation"), None);
    assert_eq!(
        std::fs::read_to_string(root.join("f.txt")).expect("f"),
        "one\nMAIN\nthree\n"
    );
    assert_eq!(
        abort(&git, root).expect_err("nothing").code(),
        "git.no-operation"
    );
}

#[test]
fn a_file_one_side_deleted_is_deleted_when_that_side_is_taken() {
    let Ok(git) = Git::located() else {
        return;
    };
    let temp = tempfile::tempdir().expect("temp");
    let root = temp.path();
    diverged(&git, root);
    run(&git, root, &["switch", "-q", "topic"]);
    run(&git, root, &["rm", "-q", "f.txt"]);
    run(&git, root, &["commit", "-q", "-m", "drop f"]);
    run(&git, root, &["switch", "-q", "main"]);
    assert!(!attempt(&git, root, &["merge", "topic"]));
    let shown = sides(&git, root, "f.txt").expect("sides");
    assert!(shown["theirs"].is_null());
    accept(&git, root, &["f.txt".to_string()], Side::Theirs).expect("theirs");
    assert!(!root.join("f.txt").exists());
    proceed(&git, root).expect("proceed");
    assert_eq!(operation(&git, root).expect("operation"), None);
}

#[test]
fn a_rebase_goes_on_instead_of_committing() {
    let Ok(git) = Git::located() else {
        return;
    };
    let temp = tempfile::tempdir().expect("temp");
    let root = temp.path();
    diverged(&git, root);
    run(&git, root, &["switch", "-q", "topic"]);
    assert!(!attempt(&git, root, &["rebase", "main"]));
    assert_eq!(
        operation(&git, root).expect("operation"),
        Some(Operation::Rebase)
    );
    let shown = sides(&git, root, "f.txt").expect("sides");
    assert_eq!(shown["theirs"], "one\nTOPIC\nthree\n");
    assert_eq!(
        proceed(&git, root).expect_err("conflicted").code(),
        "git.conflict"
    );
    resolve(&git, root, "f.txt", "one\nBOTH\nthree\n").expect("resolve");
    let scratch = temp.path().join(".scratch");
    let refused = commit(&git, root, &message("x"), &scratch).expect_err("rebase");
    assert_eq!(refused.code(), "git.operation-in-progress");
    proceed(&git, root).expect("proceed");
    assert_eq!(operation(&git, root).expect("operation"), None);
    assert_eq!(
        run(&git, root, &["log", "-1", "--format=%s"]).trim(),
        "topic"
    );
}

#[test]
fn a_cherry_pick_conflict_is_resolved_and_committed() {
    let Ok(git) = Git::located() else {
        return;
    };
    let temp = tempfile::tempdir().expect("temp");
    let root = temp.path();
    diverged(&git, root);
    assert!(!attempt(&git, root, &["cherry-pick", "topic"]));
    assert_eq!(
        operation(&git, root).expect("operation"),
        Some(Operation::CherryPick)
    );
    accept(&git, root, &["f.txt".to_string()], Side::Ours).expect("ours");
    // Taking ours leaves nothing to commit; git keeps the empty pick going on.
    resolve(&git, root, "f.txt", "one\nMAIN and TOPIC\nthree\n").expect_err("resolved already");
    std::fs::write(root.join("f.txt"), "one\nMAIN and TOPIC\nthree\n").expect("f");
    let scratch = temp.path().join(".scratch");
    let made = commit(
        &git,
        root,
        &CommitArgs {
            message: "topic, picked".into(),
            paths: vec!["f.txt".into()],
            amend: false,
            issue: None,
        },
        &scratch,
    )
    .expect("commit");
    assert_eq!(made["summary"], "topic, picked");
    assert_eq!(operation(&git, root).expect("operation"), None);
}

#[test]
fn a_file_edited_by_hand_is_marked_resolved_once_no_conflict_is_left() {
    let Ok(git) = Git::located() else {
        return;
    };
    let temp = tempfile::tempdir().expect("temp");
    let root = temp.path();
    diverged(&git, root);
    assert!(!attempt(&git, root, &["merge", "topic"]));
    let paths = ["f.txt".to_owned()];
    let left = mark(&git, root, &paths).expect_err("markers are left");
    assert_eq!(left.code(), "git.conflict-left");
    std::fs::write(root.join("f.txt"), "one\nMAIN\nTOPIC\nthree\n").expect("f");
    mark(&git, root, &paths).expect("marked");
    assert_eq!(
        run(&git, root, &["diff", "--name-only", "--diff-filter=U"]),
        ""
    );
    // It is not conflicted any more.
    assert!(mark(&git, root, &paths).is_err());
}
