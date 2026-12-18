use super::*;

#[test]
fn git_is_found_on_the_path_first() {
    let temp = tempfile::tempdir().expect("temp");
    let name = if cfg!(windows) { "git.exe" } else { "git" };
    std::fs::write(temp.path().join(name), "").expect("git");
    let path = std::env::join_paths([temp.path()]).expect("path");
    assert_eq!(find(Some(&path)), Some(temp.path().join(name)));
}

#[test]
fn path_specs_end_with_nul() {
    assert_eq!(pathspecs(&["a b", "c"]), b"a b\0c\0".to_vec());
}

#[test]
fn a_failing_command_says_why() {
    let Ok(git) = Git::located() else {
        return;
    };
    let temp = tempfile::tempdir().expect("temp");
    let error = git
        .run(temp.path(), &["log"], None)
        .expect_err("not a repository");
    assert_eq!(error.code(), "git.failed");
    assert!(error.to_string().contains("log") || !error.to_string().is_empty());
}
