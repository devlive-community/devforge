use super::*;
use crate::history::{Filter, Which, log};

/// `main` with "First" and "Main work" (b.txt), `feature` with "First" and "Rename" (a.txt to
/// c.txt) and "Feature work" (d.txt); `None` without git here.
fn repository() -> Option<(tempfile::TempDir, Git)> {
    let git = Git::located().ok()?;
    let temp = tempfile::tempdir().expect("temp");
    let root = temp.path();
    let run = |args: &[&str]| git.run(root, args, None).expect("git");
    let write = |name: &str, text: &str| std::fs::write(root.join(name), text).expect("write");
    run(&["init", "-q", "-b", "main"]);
    run(&["config", "user.name", "Ann"]);
    run(&["config", "user.email", "a@example.com"]);
    run(&["config", "commit.gpgsign", "false"]);
    write("a.txt", "one\ntwo\nthree\n");
    write("b.txt", "b\n");
    run(&["add", "-A"]);
    run(&["commit", "-q", "-m", "First"]);
    run(&["switch", "-q", "-c", "feature"]);
    run(&["mv", "a.txt", "c.txt"]);
    run(&["commit", "-q", "-m", "Rename"]);
    write("d.txt", "d\n");
    run(&["add", "-A"]);
    run(&["commit", "-q", "-m", "Feature work"]);
    run(&["switch", "-q", "main"]);
    write("b.txt", "bb\n");
    run(&["commit", "-q", "-am", "Main work"]);
    Some((temp, git))
}

fn subjects(git: &Git, root: &Path, base: &str, branch: &str, text: &str) -> Vec<String> {
    let (base, branch) = (
        tip(git, root, base).expect("base"),
        tip(git, root, branch).expect("branch"),
    );
    let which = Which::Between {
        base: &base,
        branch: &branch,
    };
    let filter = Filter {
        text: text.into(),
        ..Filter::default()
    };
    let found = log(git, root, 10, which, None, &filter).expect("log");
    found["commits"]
        .as_array()
        .expect("commits")
        .iter()
        .map(|c| c["commit"]["subject"].as_str().unwrap_or("").to_string())
        .collect()
}

#[test]
fn a_branch_shows_what_it_has_alone() {
    let Some((temp, git)) = repository() else {
        return;
    };
    let root = temp.path();
    let found = compare(&git, root, "main", "feature").expect("compare");
    assert_eq!((&found["ahead"], &found["behind"]), (&json!(2), &json!(1)));
    // What main did since is not among them.
    assert_eq!(
        found["files"],
        json!([
            { "path": "c.txt", "orig": "a.txt", "status": "R" },
            { "path": "d.txt", "orig": null, "status": "A" },
        ])
    );
    let (from, to) = (
        found["from"].as_str().expect("from"),
        found["to"].as_str().expect("to"),
    );
    let renamed = sides(&git, root, from, to, "c.txt", Some("a.txt")).expect("sides");
    assert_eq!(renamed["before"], renamed["after"]);
    assert_eq!(
        subjects(&git, root, "main", "feature", ""),
        ["Feature work", "Rename"]
    );
    assert_eq!(subjects(&git, root, "feature", "HEAD", ""), ["Main work"]);
    // A hash of a commit both have, or the other alone, is not found among them.
    let first = tip(&git, root, "main").expect("main");
    assert!(subjects(&git, root, "main", "feature", &first).is_empty());
}

#[test]
fn a_branch_that_is_not_there_says_so() {
    let Some((temp, git)) = repository() else {
        return;
    };
    for name in ["gone", "--all", "main~1"] {
        let error = compare(&git, temp.path(), "main", name).expect_err("unknown");
        assert_eq!(error.code(), "git.branch-unknown");
    }
}

#[test]
fn branches_that_share_nothing_are_compared_whole() {
    let Some((temp, git)) = repository() else {
        return;
    };
    let root = temp.path();
    let run = |args: &[&str]| git.run(root, args, None).expect("git");
    run(&["switch", "-q", "--orphan", "pages"]);
    std::fs::write(root.join("index.html"), "hi\n").expect("write");
    run(&["add", "-A"]);
    run(&["commit", "-q", "-m", "Pages"]);
    let found = compare(&git, root, "main", "pages").expect("compare");
    assert_eq!((&found["ahead"], &found["behind"]), (&json!(1), &json!(2)));
    assert_eq!(found["files"].as_array().expect("files").len(), 3);
}
