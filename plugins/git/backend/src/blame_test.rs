use super::*;

#[test]
fn offsets_are_read_in_minutes() {
    assert_eq!(offset_minutes("+0800"), 480);
    assert_eq!(offset_minutes("-0530"), -330);
    assert_eq!(offset_minutes("+0000"), 0);
}

#[test]
fn dates_are_the_author_s_own() {
    assert_eq!(civil(0), (1970, 1, 1));
    assert_eq!(civil(19_723), (2024, 1, 1));
    // 2024-02-29 23:30 UTC is already March 1st at +08:00.
    let time = 1_709_249_400;
    assert_eq!(dates(time, 0).1, "2024-02-29 23:30");
    assert_eq!(dates(time, 480).0, "2024-03-01");
}

#[test]
fn porcelain_names_each_commit_once() {
    let a = "a".repeat(40);
    let out = format!(
        "{a} 1 1 2\nauthor Ann\nauthor-time 0\nauthor-tz +0000\nsummary First\nfilename f\n\tone\n{a} 2 2\n\ttwo\n{UNCOMMITTED} 3 3 1\nauthor Not Committed Yet\nsummary Version of f from f\n\tthree\n"
    );
    let (lines, origins) = parse(&out);
    assert_eq!(lines.len(), 3);
    assert_eq!(origins[&a].author, "Ann");
    let shown = annotations(&lines, &origins);
    assert_eq!(shown.len(), 2);
    assert_eq!(shown[1]["line"], 2);
    assert_eq!(shown[0]["text"], "1970-01-01 Ann");
    assert_eq!(shown[0]["key"], a);
    assert_eq!(shown[0]["inline"], "Ann, 1970-01-01 · First");
    assert!(
        shown[0]["tooltip"]
            .as_str()
            .is_some_and(|t| t.ends_with("\nFirst"))
    );
}

#[test]
fn a_file_is_blamed_as_the_editor_has_it() {
    let Ok(git) = Git::located() else {
        return;
    };
    let temp = tempfile::tempdir().expect("temp");
    let root = temp.path();
    let run = |args: &[&str]| git.run(root, args, None).expect("git");
    run(&["init", "-q", "-b", "main"]);
    let file = root.join("f.txt");
    std::fs::write(&file, "one\n").expect("f");
    assert_eq!(
        annotate(&git, &file, "one\n").expect("blame")["reason"],
        "blame.untracked"
    );
    run(&["add", "f.txt"]);
    assert_eq!(
        annotate(&git, &file, "one\n").expect("blame")["reason"],
        "blame.no-commits"
    );
    run(&[
        "-c",
        "user.name=Ann",
        "-c",
        "user.email=a@example.com",
        "commit",
        "-q",
        "-m",
        "First",
    ]);
    // A line typed in the editor and not saved has no annotation.
    let answer = annotate(&git, &file, "new\none\n").expect("blame");
    let lines = answer["lines"].as_array().expect("lines");
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0]["line"], 2);
    assert!(
        lines[0]["text"]
            .as_str()
            .is_some_and(|t| t.ends_with(" Ann"))
    );
    let outside = tempfile::tempdir().expect("outside");
    assert_eq!(
        annotate(&git, &outside.path().join("x.txt"), "").expect("blame")["reason"],
        "blame.no-repository"
    );
}
