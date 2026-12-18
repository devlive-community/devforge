use super::*;

#[test]
fn reads_the_branch_and_its_distance_from_upstream() {
    let out = "# branch.oid 1234abcd\0# branch.head main\0# branch.upstream origin/main\0# branch.ab +2 -1\0";
    let status = parse(out);
    assert_eq!(
        status.branch,
        Branch {
            name: Some("main".into()),
            commit: Some("1234abcd".into()),
            upstream: Some("origin/main".into()),
            ahead: 2,
            behind: 1,
        }
    );
    assert!(status.changes.is_empty());
}

#[test]
fn a_new_repository_has_no_commit_and_a_detached_head_no_name() {
    let status = parse("# branch.oid (initial)\0# branch.head (detached)\0");
    assert_eq!(status.branch.commit, None);
    assert_eq!(status.branch.name, None);
}

#[test]
fn reads_every_kind_of_change() {
    let out = concat!(
        "1 .M N... 100644 100644 100644 aaa aaa src/a b.txt\0",
        "1 A. N... 000000 100644 100644 000 bbb new.txt\0",
        "1 D. N... 100644 000000 000000 ccc 000 gone.txt\0",
        "2 R. N... 100644 100644 100644 ddd ddd R100 to.txt\0from.txt\0",
        "u UU N... 100644 100644 100644 100644 e1 e2 e3 both.txt\0",
        "? notes/todo.md\0",
        "! ignored.log\0",
    );
    let changes = parse(out).changes;
    assert_eq!(changes.len(), 6);
    assert_eq!(changes[0].path, "src/a b.txt");
    assert_eq!((changes[0].index, changes[0].worktree), ('.', 'M'));
    assert_eq!(changes[0].state(), State::Modified);
    assert_eq!(changes[1].state(), State::Added);
    assert!(!changes[1].in_head());
    assert_eq!(changes[2].state(), State::Deleted);
    assert_eq!(changes[3].path, "to.txt");
    assert_eq!(changes[3].orig.as_deref(), Some("from.txt"));
    assert_eq!(changes[3].state(), State::Renamed);
    assert!(changes[3].in_head());
    assert_eq!(changes[4].path, "both.txt");
    assert_eq!(changes[4].state(), State::Conflict);
    assert_eq!(changes[5].path, "notes/todo.md");
    assert_eq!(changes[5].state(), State::Unversioned);
}
