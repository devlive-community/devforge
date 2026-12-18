use super::*;

#[test]
fn tracking_counts_are_read() {
    assert_eq!(track("ahead 2, behind 1"), (2, 1));
    assert_eq!(track("behind 3"), (0, 3));
    assert_eq!(track(""), (0, 0));
    assert_eq!(track("gone"), (0, 0));
}

#[test]
fn refs_are_read_without_remote_heads() {
    let out = "refs/heads/main\0origin/main\0ahead 1\0abc1234\0*\nrefs/heads/dev\0\0\0def5678\0 \nrefs/remotes/origin/HEAD\0\0\0abc1234\0 \nrefs/remotes/origin/main\0\0\0abc1234\0 \n";
    let branches = parse(out);
    assert_eq!(branches.len(), 3);
    assert!(branches[0].current && !branches[0].remote);
    assert_eq!(branches[0].upstream.as_deref(), Some("origin/main"));
    assert_eq!(branches[0].ahead, 1);
    assert_eq!(branches[1].upstream, None);
    assert_eq!(branches[2].name, "origin/main");
    assert!(branches[2].remote);
}

#[test]
fn branches_are_made_checked_out_and_deleted() {
    let Ok(git) = Git::located() else {
        return;
    };
    let temp = tempfile::tempdir().expect("temp");
    let root = temp.path();
    let run = |args: &[&str]| {
        let mut all = vec![
            "-c",
            "user.name=Ann",
            "-c",
            "user.email=a@example.com",
            "-c",
            "commit.gpgsign=false",
        ];
        all.extend_from_slice(args);
        git.run(root, &all, None).expect("git")
    };
    run(&["init", "-q", "-b", "main"]);
    std::fs::write(root.join("a.txt"), "one\n").expect("a");
    run(&["add", "-A"]);
    run(&["commit", "-q", "-m", "First"]);
    assert_eq!(
        create(&git, root, "bad..name", None, false)
            .expect_err("invalid")
            .code(),
        "git.branch-invalid"
    );
    create(&git, root, "feature", None, true).expect("create");
    assert_eq!(list(&git, root).expect("list")["current"], "feature");
    std::fs::write(root.join("b.txt"), "b\n").expect("b");
    run(&["add", "-A"]);
    run(&["commit", "-q", "-m", "Feature work"]);
    checkout(&git, root, "main").expect("checkout");
    assert_eq!(list(&git, root).expect("list")["current"], "main");
    assert_eq!(
        delete(&git, root, "main", false)
            .expect_err("current")
            .code(),
        "git.branch-current"
    );
    assert_eq!(
        delete(&git, root, "feature", false)
            .expect_err("unmerged")
            .code(),
        "git.branch-not-merged"
    );
    delete(&git, root, "feature", true).expect("forced");
    let names: Vec<String> = parse(
        &git.text(root, &["for-each-ref", FORMAT, "refs/heads"], None)
            .expect("refs"),
    )
    .into_iter()
    .map(|b| b.name)
    .collect();
    assert_eq!(names, ["main"]);
    assert_eq!(
        checkout(&git, root, "nope").expect_err("unknown").code(),
        "git.branch-unknown"
    );
}
