use super::*;

fn commit(hash: &str, parents: &[&str]) -> Commit {
    Commit {
        hash: hash.into(),
        parents: parents.iter().map(|p| p.to_string()).collect(),
        ..Commit::default()
    }
}

#[test]
fn log_records_are_read() {
    let out = "aaaa\u{1f}bbbb cccc\u{1f}Ann\u{1f}a@x\u{1f}10\u{1f}Merge it\u{1f}HEAD -> main, tag: v1\u{1e}\nbbbb\u{1f}\u{1f}Bo\u{1f}b@x\u{1f}5\u{1f}First\u{1f}\u{1e}\n";
    let commits = parse_log(out);
    assert_eq!(commits.len(), 2);
    assert_eq!(commits[0].parents, ["bbbb", "cccc"]);
    assert_eq!(commits[0].refs, ["HEAD -> main", "tag: v1"]);
    assert_eq!(commits[0].time, 10);
    assert!(commits[1].parents.is_empty() && commits[1].refs.is_empty());
}

#[test]
fn a_straight_history_stays_in_one_lane() {
    let rows = graph(&[commit("c", &["b"]), commit("b", &["a"]), commit("a", &[])]);
    assert!(rows.iter().all(|row| row.lane == 0 && row.width == 1));
    assert_eq!(
        rows[0].segments,
        vec![Segment {
            from: (0, 1),
            to: (0, 2),
            color: 0
        }]
    );
    // The first commit ends its lane at its dot.
    assert_eq!(
        rows[2].segments,
        vec![Segment {
            from: (0, 0),
            to: (0, 1),
            color: 0
        }]
    );
}

#[test]
fn a_merge_opens_a_lane_that_joins_again_at_the_fork() {
    // m merges f into d; f and d both come from a.
    let rows = graph(&[
        commit("m", &["d", "f"]),
        commit("f", &["a"]),
        commit("d", &["a"]),
        commit("a", &[]),
    ]);
    assert_eq!(rows[0].lane, 0);
    assert_eq!(rows[0].width, 2);
    assert!(rows[0].segments.contains(&Segment {
        from: (0, 1),
        to: (1, 2),
        color: rows[1].color
    }));
    assert_eq!(rows[1].lane, 1);
    assert_eq!(rows[2].lane, 0);
    // At d the two lanes join: both wait for a, so d's line goes into the one of f, which
    // moves over to the first lane.
    assert!(rows[2].segments.contains(&Segment {
        from: (0, 1),
        to: (0, 2),
        color: rows[2].color
    }));
    assert!(rows[2].segments.contains(&Segment {
        from: (1, 0),
        to: (0, 2),
        color: rows[1].color
    }));
    assert_eq!(rows[3].lane, 0);
    assert_eq!(rows[3].width, 1);
}

#[test]
fn name_status_reads_renames() {
    let out = "M\0a.txt\0R100\0old.txt\0new.txt\0D\0gone.txt\0";
    let files = parse_name_status(out);
    assert_eq!(files.len(), 3);
    assert_eq!(files[1].orig.as_deref(), Some("old.txt"));
    assert_eq!(files[1].path, "new.txt");
    assert_eq!(files[2].status, 'D');
}

#[test]
fn a_commit_s_files_and_versions_are_shown() {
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
    std::fs::write(root.join("a.txt"), "two\n").expect("a");
    std::fs::write(root.join("b.txt"), "b\n").expect("b");
    run(&["add", "-A"]);
    run(&["commit", "-q", "-m", "Second\n\nWith a body"]);
    let logged = log(&git, root, 10, Which::Head, None, &Filter::default()).expect("log");
    let commits = logged["commits"].as_array().expect("commits");
    assert_eq!(commits.len(), 2);
    assert_eq!(logged["more"], false);
    let head = commits[0]["commit"]["hash"]
        .as_str()
        .expect("hash")
        .to_string();
    assert_eq!(commits[0]["commit"]["subject"], "Second");
    assert_eq!(
        log(&git, root, 1, Which::Head, None, &Filter::default()).expect("log")["more"],
        true
    );
    // A file's history: only the commits that changed it.
    let of_b = log(
        &git,
        root,
        10,
        Which::Head,
        Some("b.txt"),
        &Filter::default(),
    )
    .expect("log of b");
    let subjects: Vec<&str> = of_b["commits"]
        .as_array()
        .expect("commits")
        .iter()
        .filter_map(|entry| entry["commit"]["subject"].as_str())
        .collect();
    assert_eq!(subjects, ["Second"]);
    assert_eq!(
        log(
            &git,
            root,
            10,
            Which::Head,
            Some("a.txt"),
            &Filter::default()
        )
        .expect("log of a")["commits"]
            .as_array()
            .map(Vec::len),
        Some(2)
    );
    let shown = details(&git, root, &head).expect("details");
    assert_eq!(shown["message"], "Second\n\nWith a body");
    let files = shown["files"].as_array().expect("files");
    assert_eq!(files.len(), 2);
    let first = commits[1]["commit"]["hash"]
        .as_str()
        .expect("hash")
        .to_string();
    let root_files = details(&git, root, &first).expect("details");
    assert_eq!(root_files["files"][0]["path"], "a.txt");
    let compared = compare_at(&git, root, &head, "a.txt", None).expect("compare");
    assert_eq!(
        (compared["before"].as_str(), compared["after"].as_str()),
        (Some("one\n"), Some("two\n"))
    );
    let added = compare_at(&git, root, &head, "b.txt", None).expect("compare");
    assert_eq!(added["before"], "");
    assert_eq!(
        details(&git, root, "--all").expect_err("not a hash").code(),
        "git.commit-unknown"
    );
}

#[test]
fn a_log_is_narrowed_by_words_authors_and_hashes() {
    let Ok(git) = Git::located() else {
        return;
    };
    let temp = tempfile::tempdir().expect("temp");
    let root = temp.path();
    git.run(root, &["init", "-q", "-b", "main"], None)
        .expect("init");
    for (author, message) in [
        ("Ann", "Add the parser"),
        ("Bo", "Fix [the] parser"),
        ("Ann", "Write docs"),
    ] {
        let name = format!("user.name={author}");
        let email = format!("user.email={}@example.com", author.to_lowercase());
        git.run(
            root,
            &[
                "-c",
                &name,
                "-c",
                &email,
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                message,
            ],
            None,
        )
        .expect("commit");
    }
    let find = |text: &str, author: &str| {
        let filter = Filter {
            text: text.into(),
            author: author.into(),
        };
        log(&git, root, 10, Which::All, None, &filter).expect("log")["commits"]
            .as_array()
            .expect("commits")
            .clone()
    };
    let subjects = |found: &[Value]| {
        found
            .iter()
            .filter_map(|entry| entry["commit"]["subject"].as_str().map(str::to_string))
            .collect::<Vec<_>>()
    };
    let parser = find("PARSER", "");
    assert_eq!(subjects(&parser), ["Fix [the] parser", "Add the parser"]);
    // Commits left out would leave their lanes open.
    assert!(
        parser
            .iter()
            .all(|entry| entry["graph"]["segments"] == json!([]))
    );
    assert_eq!(subjects(&find("[the]", "")), ["Fix [the] parser"]);
    assert_eq!(subjects(&find("parser", "ann")), ["Add the parser"]);
    assert_eq!(subjects(&find("", "BO@example")), ["Fix [the] parser"]);
    assert!(find("nothing like it", "").is_empty());
    let hash = parser[1]["commit"]["hash"].as_str().expect("hash");
    assert_eq!(subjects(&find(&hash[..10], "")), ["Add the parser"]);
    assert!(find(&hash[..10], "bo").is_empty());
}
