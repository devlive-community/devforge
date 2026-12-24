use super::*;
use crate::commits::tests::{hash, repository, text};

fn step(hash: &str, action: Action, message: Option<&str>) -> Step {
    Step {
        hash: hash.into(),
        action,
        message: message.map(str::to_string),
    }
}

/// `repository` with a fourth commit adding `it's.txt`; the hashes, the oldest first.
fn four() -> Option<(tempfile::TempDir, Git, Vec<String>)> {
    let (temp, git) = repository()?;
    let root = temp.path();
    fs::write(root.join("h.txt"), "h\n").expect("write");
    git.run(root, &["add", "-A"], None).expect("add");
    git.run(root, &["commit", "-q", "-m", "four\n\nWhy"], None)
        .expect("commit");
    let all = ["HEAD~3", "HEAD~2", "HEAD~1", "HEAD"];
    let hashes = all.iter().map(|r| hash(&git, root, r)).collect();
    Some((temp, git, hashes))
}

fn messages(git: &Git, root: &Path) -> Vec<String> {
    let out = git.text(root, &["log", "--reverse", "--format=%B%x1e"], None);
    out.expect("log")
        .split('\u{1e}')
        .map(|m| m.trim().to_string())
        .filter(|m| !m.is_empty())
        .collect()
}

#[test]
fn commits_are_reordered_renamed_joined_and_dropped() {
    let Some((temp, git, all)) = four() else {
        return;
    };
    let root = temp.path();
    let plan = plan(&git, root, &all[1]).expect("plan");
    let listed: Vec<_> = plan["commits"]
        .as_array()
        .expect("commits")
        .iter()
        .collect();
    assert_eq!(listed.len(), 3);
    assert_eq!(listed[0]["message"], "two");
    assert_eq!(listed[2]["message"], "four\n\nWhy");
    assert_eq!(plan["pushed"], 0);

    let steps = [
        step(&all[3], Action::Reword, Some("it's four\n\n# kept")),
        step(&all[2], Action::Squash, None),
        step(&all[1], Action::Pick, None),
    ];
    let done = run(&git, root, &all[1], &steps).expect("rebase");
    assert_eq!(done["conflicts"], false);
    assert_eq!(
        messages(&git, root),
        ["base", "it's four\n\n# kept\n\nthree", "two"]
    );
    assert_eq!(text(root, "f.txt"), "two\n");
    assert!(
        !conflicts::git_dir(&git, root)
            .expect("dir")
            .join(MESSAGES)
            .exists()
    );

    // From the first commit of all, one left out and one joined without a word.
    let base = hash(&git, root, "HEAD~2");
    let steps = [
        step(&base, Action::Pick, None),
        step(&hash(&git, root, "HEAD~1"), Action::Drop, None),
        step(&hash(&git, root, "HEAD"), Action::Fixup, None),
    ];
    run(&git, root, &base, &steps).expect("rebase");
    assert_eq!(messages(&git, root), ["base"]);
    assert!(!root.join("h.txt").exists());
    assert_eq!(text(root, "f.txt"), "two\n");
}

#[test]
fn messages_are_given_after_conflicts_too() {
    let Some((temp, git, all)) = four() else {
        return;
    };
    let root = temp.path();
    fs::write(root.join("f.txt"), "five\n").expect("write");
    git.run(root, &["commit", "-q", "-am", "five"], None)
        .expect("commit");
    let five = hash(&git, root, "HEAD");
    // Without "two", "five" does not fit.
    let steps = [
        step(&all[1], Action::Drop, None),
        step(&five, Action::Reword, Some("cinq")),
        step(&all[2], Action::Pick, None),
        step(&all[3], Action::Pick, None),
    ];
    let stopped = run(&git, root, &all[1], &steps).expect("rebase");
    assert_eq!(stopped["conflicts"], true);
    conflicts::resolve(&git, root, "f.txt", "both\n").expect("resolve");
    conflicts::proceed(&git, root).expect("proceed");
    assert_eq!(
        messages(&git, root),
        ["base", "cinq", "three", "four\n\nWhy"]
    );

    // Resolved to nothing, the commit goes, and the one before it keeps its message.
    let five = hash(&git, root, "HEAD~2");
    fs::write(root.join("f.txt"), "six\n").expect("write");
    git.run(root, &["commit", "-q", "-am", "six"], None)
        .expect("commit");
    let six = hash(&git, root, "HEAD");
    let steps = [
        step(&five, Action::Drop, None),
        step(&six, Action::Reword, Some("seis")),
        step(&hash(&git, root, "HEAD~2"), Action::Pick, None),
        step(&hash(&git, root, "HEAD~1"), Action::Pick, None),
    ];
    assert_eq!(
        run(&git, root, &five, &steps).expect("rebase")["conflicts"],
        true
    );
    conflicts::resolve(&git, root, "f.txt", "one\n").expect("resolve");
    conflicts::proceed(&git, root).expect("proceed");
    let left = messages(&git, root);
    assert_eq!(left.first().map(String::as_str), Some("base"));
    assert_eq!(&left[left.len() - 2..], ["three", "four\n\nWhy"]);
}

#[test]
fn what_cannot_be_replayed_is_refused_before_anything_changes() {
    let Some((temp, git, all)) = four() else {
        return;
    };
    let root = temp.path();
    let pick = |i: usize| step(&all[i], Action::Pick, None);
    let code = |from: &str, steps: &[Step]| {
        run(&git, root, from, steps)
            .expect_err("refused")
            .code()
            .to_string()
    };
    assert_eq!(code(&all[2], &[pick(2)]), "git.rebase-stale");
    let dropped = |i: usize| step(&all[i], Action::Drop, None);
    assert_eq!(
        code(&all[2], &[dropped(2), dropped(3)]),
        "git.rebase-nothing"
    );
    let joined = step(&all[3], Action::Fixup, None);
    assert_eq!(code(&all[2], &[dropped(2), joined]), "git.rebase-first");
    let silent = step(&all[2], Action::Reword, Some(" "));
    assert_eq!(code(&all[2], &[silent, pick(3)]), "git.no-message");

    fs::write(root.join("f.txt"), "edited\n").expect("write");
    assert_eq!(code(&all[2], &[pick(2), pick(3)]), "git.rebase-uncommitted");
    git.run(root, &["checkout", "-q", "--", "f.txt"], None)
        .expect("checkout");

    git.run(root, &["switch", "-q", "-c", "side", &all[1]], None)
        .expect("switch");
    assert_eq!(code(&all[2], &[pick(2)]), "git.rebase-not-on-branch");
    fs::write(root.join("s.txt"), "s\n").expect("write");
    git.run(root, &["add", "-A"], None).expect("add");
    git.run(root, &["commit", "-q", "-m", "side"], None)
        .expect("commit");
    git.run(root, &["merge", "-q", "--no-edit", "main"], None)
        .expect("merge");
    assert_eq!(code(&all[1], &[pick(1)]), "git.rebase-merges");
    assert_eq!(text(root, "g.txt"), "g\n");
}
