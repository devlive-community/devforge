use super::*;

#[test]
fn the_list_is_read() {
    let out = "worktree /p/app\nHEAD 0123456789abcdef\nbranch refs/heads/main\n\nworktree /p/app fix\nHEAD fedcba9876543210\ndetached\nlocked for now\n\nworktree /p/gone\nHEAD fedcba9876543210\nbranch refs/heads/a/b\nprunable gitdir file points to non-existent location\n\n";
    let trees = parse(out);
    assert_eq!(trees.len(), 3);
    assert!(trees[0].main && trees[0].branch.as_deref() == Some("main"));
    assert_eq!(trees[1].path, Path::new("/p/app fix"));
    assert_eq!(
        (trees[1].branch.as_deref(), trees[1].commit.as_str()),
        (None, "fedcba98")
    );
    assert!(trees[1].locked && !trees[1].main);
    assert!(trees[2].missing && trees[2].branch.as_deref() == Some("a/b"));
    assert_eq!(
        parse("worktree /p/x.git\nbare\n\nworktree /p/x\nHEAD 01\n").len(),
        1
    );
}

#[test]
fn working_trees_are_made_and_removed() {
    let Ok(git) = Git::located() else {
        return;
    };
    let temp = tempfile::tempdir().expect("temp");
    let folder = std::fs::canonicalize(temp.path()).expect("a real path");
    let root = folder.join("app");
    std::fs::create_dir(&root).expect("a folder");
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
        git.run(&root, &all, None).expect("git")
    };
    run(&["init", "-q", "-b", "main"]);
    std::fs::write(root.join("a.txt"), "one\n").expect("a file");
    run(&["add", "-A"]);
    run(&["commit", "-q", "-m", "one"]);
    run(&["branch", "old"]);
    let code = |result: Result<Value>| result.expect_err("a failure").code().to_string();

    let fix = folder.join("app-fix");
    add(&git, &root, &fix, &Wanted::New("fix")).expect("a working tree");
    assert!(fix.join("a.txt").is_file());
    assert_eq!(
        code(add(&git, &root, &fix, &Wanted::New("other"))),
        "git.worktree-taken"
    );
    let other = folder.join("app-old");
    let again = add(&git, &root, &other, &Wanted::Existing("fix"));
    assert_eq!(code(again), "git.worktree-branch");
    assert_eq!(
        code(add(&git, &root, &other, &Wanted::Existing("no"))),
        "git.branch-unknown"
    );
    assert_eq!(
        code(add(&git, &root, &other, &Wanted::New("a..b"))),
        "git.branch-invalid"
    );
    assert_eq!(
        code(add(&git, &root, Path::new("x"), &Wanted::New("x"))),
        "git.worktree-path"
    );
    add(&git, &root, &other, &Wanted::Existing("old")).expect("a working tree");

    // Seen from another one, that one is the current one.
    let trees = all(&git, &fix).expect("the list");
    let state = |tree: &Worktree| {
        (
            tree.branch.clone().unwrap_or_default(),
            tree.main,
            tree.current,
        )
    };
    let states: Vec<_> = trees.iter().map(state).collect();
    let state = |name: &str, main, current| (name.to_string(), main, current);
    assert_eq!(
        states,
        [
            state("main", true, false),
            state("fix", false, true),
            state("old", false, false)
        ]
    );
    let paths: Vec<PathBuf> = trees.into_iter().map(|tree| tree.path).collect();

    let code = |result: Result<()>| result.expect_err("a failure").code().to_string();
    assert_eq!(
        code(remove(&git, &root, &paths[0], true)),
        "git.worktree-current"
    );
    assert_eq!(
        code(remove(&git, &root, &folder.join("none"), true)),
        "git.worktree-unknown"
    );
    std::fs::write(fix.join("new.txt"), "x").expect("a file");
    assert_eq!(
        code(remove(&git, &root, &paths[1], false)),
        "git.worktree-changed"
    );
    remove(&git, &root, &paths[1], true).expect("removed");
    assert!(!fix.exists());
    // One whose folder is gone already leaves the list.
    std::fs::remove_dir_all(&other).expect("gone");
    assert!(all(&git, &root).expect("the list")[1].missing);
    remove(&git, &root, &paths[2], false).expect("removed");
    assert_eq!(all(&git, &root).expect("the list").len(), 1);
    run(&["rev-parse", "--verify", "fix"]);
}
