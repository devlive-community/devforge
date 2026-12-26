use super::*;
use crate::commits::tests::{hash, repository};

/// [`repository`] with eight more commits, `n1` to `n8`; `broken` appears in the fifth.
fn long() -> Option<(tempfile::TempDir, Git)> {
    let (temp, git) = repository()?;
    for n in 1..=8 {
        std::fs::write(temp.path().join("n.txt"), n.to_string()).expect("written");
        if n == 5 {
            std::fs::write(temp.path().join("broken"), "").expect("written");
        }
        git.run(temp.path(), &["add", "-A"], None).expect("added");
        let message = format!("n{n}");
        git.run(temp.path(), &["commit", "-q", "-m", &message], None)
            .expect("committed");
    }
    Some((temp, git))
}

fn search(git: &Git, root: &Path) -> Search {
    state(git, root).expect("read").expect("a search")
}

#[test]
fn the_commit_that_broke_it_is_found() {
    let Some((temp, git)) = long() else { return };
    let root = temp.path();
    assert_eq!(state(&git, root).expect("read"), None);
    assert_eq!(end(&git, root).expect_err("none").code(), "git.no-bisect");
    start(&git, root, "HEAD~8", "main").expect("started");
    let first = search(&git, root);
    assert_eq!((first.left, first.steps, first.over()), (7, 3, false));
    assert_eq!(first.marks.len(), 2);
    let again = start(&git, root, "HEAD~1", "HEAD").expect_err("under way");
    assert_eq!(again.code(), "git.bisect-in-progress");
    for _ in 0..first.steps {
        let verdict = if root.join("broken").exists() {
            Verdict::Bad
        } else {
            Verdict::Good
        };
        mark(&git, root, None, verdict).expect("marked");
        if search(&git, root).over() {
            break;
        }
    }
    let found = search(&git, root).found.expect("found");
    assert_eq!(
        (found.subject.as_str(), found.author.as_str()),
        ("n5", "Ann")
    );
    end(&git, root).expect("ended");
    assert_eq!(state(&git, root).expect("read"), None);
    let branch = git.text(root, &["symbolic-ref", "--short", "HEAD"], None);
    assert_eq!(branch.expect("a branch").trim(), "main");
}

#[test]
fn skipped_commits_leave_several() {
    let Some((temp, git)) = long() else { return };
    let root = temp.path();
    let (four, five) = (hash(&git, root, "main~4"), hash(&git, root, "main~3"));
    start(&git, root, "main~5", "main~2").expect("started");
    mark(&git, root, Some(&four), Verdict::Skip).expect("skipped");
    assert!(!search(&git, root).over());
    mark(&git, root, Some(&five), Verdict::Skip).expect("skipped");
    let over = search(&git, root);
    assert_eq!((over.found, over.among.len(), over.left), (None, 3, 0));
}

#[test]
fn a_search_needs_an_order_and_no_changes() {
    let Some((temp, git)) = long() else { return };
    let root = temp.path();
    let code = |good: &str, bad: &str| {
        let refused = start(&git, root, good, bad).expect_err("refused");
        assert_eq!(state(&git, root).expect("read"), None);
        refused.code().to_string()
    };
    assert_eq!(code("main", "main~1"), "git.bisect-order");
    assert_eq!(code("main", "main"), "git.bisect-order");
    assert_eq!(code("main~1", "--help"), "git.commit-unknown");
    assert_eq!(code("main~1", "nowhere"), "git.commit-unknown");
    std::fs::write(root.join("f.txt"), "changed").expect("written");
    assert_eq!(code("main~1", "main"), "git.rebase-uncommitted");
}

#[test]
fn a_command_tells() {
    let temp = tempfile::tempdir().expect("a folder");
    let go = AtomicBool::new(false);
    let said = std::cell::RefCell::new(Vec::new());
    let say = |line: &str| said.borrow_mut().push(line.trim().to_string());
    let run = |line: &str| test(temp.path(), line, &go, &say);
    assert_eq!(run("echo hello").expect("run"), Verdict::Good);
    assert_eq!(*said.borrow(), ["hello"]);
    assert_eq!(run("exit 3").expect("run"), Verdict::Bad);
    assert_eq!(run("exit 125").expect("run"), Verdict::Skip);
    let gone = run("exit 127").expect_err("not found");
    assert_eq!(gone.code(), "git.bisect-command");
}

#[cfg(unix)]
#[test]
fn a_command_is_stopped_with_what_it_started() {
    let temp = tempfile::tempdir().expect("a folder");
    let stopped = AtomicBool::new(false);
    let say = |_: &str| stopped.store(true, Ordering::Relaxed);
    let line = "(sleep 2; touch late) & echo started; wait";
    let ended = test(temp.path(), line, &stopped, &say).expect_err("stopped");
    assert!(ended.is_cancelled());
    std::thread::sleep(Duration::from_millis(2300));
    assert!(!temp.path().join("late").exists());
}
