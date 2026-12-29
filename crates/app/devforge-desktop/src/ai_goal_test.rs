use super::*;

/// How judging in `root` ends, and the states told of.
fn judge(goal: &mut Goal, root: &Path) -> (Judged, Vec<String>) {
    let mut states = Vec::new();
    let judged = goal.judge(root, &CancellationToken::new(), &mut |step| {
        states.push(step["state"].as_str().unwrap_or_default().to_string());
    });
    (judged, states)
}

#[test]
fn a_task_goes_on_until_the_command_succeeds() {
    let dir = tempfile::tempdir().expect("project");
    let mut goal = Goal::new(Some(" git --version && cd made "));
    let (judged, states) = judge(&mut goal, dir.path());
    assert!(
        matches!(&judged, Judged::GoOn(text) if text.starts_with(NOT_YET) && text.contains("cd made"))
    );
    assert_eq!(states, ["running", "failed"]);
    std::fs::create_dir(dir.path().join("made")).expect("made");
    goal.touch();
    let (judged, states) = judge(&mut goal, dir.path());
    assert_eq!(
        (judged, states),
        (Judged::End, vec!["running".into(), "met".into()])
    );
    assert!(
        judge(&mut goal, dir.path()).1.is_empty(),
        "met once is enough"
    );
}

#[test]
fn it_ends_when_nothing_changes_or_it_fails_too_often() {
    let dir = tempfile::tempdir().expect("project");
    let mut goal = Goal::new(Some("exit 3"));
    assert!(matches!(judge(&mut goal, dir.path()).0, Judged::GoOn(_)));
    assert_eq!(
        judge(&mut goal, dir.path()),
        (Judged::End, vec!["unchanged".into()])
    );

    let mut goal = Goal::new(Some("exit 3"));
    for _ in 1..ROUNDS {
        assert!(matches!(judge(&mut goal, dir.path()).0, Judged::GoOn(_)));
        goal.touch();
    }
    assert_eq!(judge(&mut goal, dir.path()).1, ["running", "given-up"]);
}

#[test]
fn commands_alone_have_it_go_on_only_twice() {
    let dir = tempfile::tempdir().expect("project");
    let mut goal = Goal::new(Some("exit 3"));
    for _ in 0..=COMMANDS_ONLY {
        assert!(matches!(judge(&mut goal, dir.path()).0, Judged::GoOn(_)));
        goal.ran_command();
        goal.ran_command();
    }
    assert_eq!(judge(&mut goal, dir.path()).1, ["unchanged"]);
}

#[test]
fn a_task_without_a_command_just_ends() {
    let dir = tempfile::tempdir().expect("project");
    for command in [None, Some("  ")] {
        assert_eq!(
            judge(&mut Goal::new(command), dir.path()),
            (Judged::End, Vec::new())
        );
    }
}
