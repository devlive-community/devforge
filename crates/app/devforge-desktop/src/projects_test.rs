use std::sync::Arc;

use crate::testing::{FakeShell, projects};

#[test]
fn opening_a_directory_shows_it_and_records_it() {
    let temp = tempfile::tempdir().expect("temp");
    let dir = temp.path().join("demo");
    std::fs::create_dir(&dir).expect("dir");
    let shell = Arc::new(FakeShell::default());
    let projects = projects(&shell);

    let opened = projects.open(&dir).expect("open");
    assert_eq!(opened.name, "demo");
    let canonical = devforge_base::path::canonical(&dir)
        .expect("canonical")
        .display()
        .to_string();
    assert_eq!(opened.path, canonical);
    assert_eq!(*shell.shown.lock().expect("shown"), vec![opened]);
    let recent = projects.recent().list().expect("list");
    assert_eq!(recent.len(), 1);
    assert_eq!(recent[0].path, canonical);
}

#[test]
fn refuses_missing_paths_and_files() {
    let temp = tempfile::tempdir().expect("temp");
    let file = temp.path().join("file.txt");
    std::fs::write(&file, "x").expect("file");
    let shell = Arc::new(FakeShell::default());
    let projects = projects(&shell);

    let missing = projects
        .open(&temp.path().join("gone"))
        .expect_err("missing");
    assert_eq!(missing.code(), "project.not-found");
    let not_dir = projects.open(&file).expect_err("file");
    assert_eq!(not_dir.code(), "project.not-a-directory");
    assert!(shell.shown.lock().expect("shown").is_empty());
    assert!(projects.recent().list().expect("list").is_empty());
}

#[test]
fn picking_opens_the_chosen_directory_or_nothing() {
    let temp = tempfile::tempdir().expect("temp");
    let shell = Arc::new(FakeShell::default());
    let projects = projects(&shell);
    assert_eq!(projects.pick_and_open().expect("cancelled"), None);

    *shell.pick.lock().expect("pick") = Some(temp.path().to_path_buf());
    let opened = projects.pick_and_open().expect("picked");
    assert!(opened.is_some());
    assert_eq!(shell.shown.lock().expect("shown").len(), 1);
}

#[test]
fn only_web_addresses_open_in_the_browser() {
    let shell = Arc::new(FakeShell::default());
    let projects = projects(&shell);
    projects
        .open_url("https://github.com/a/b/pull/1")
        .expect("https");
    for bad in [
        "file:///etc/passwd",
        "javascript:alert(1)",
        "https://",
        "http://a b",
        "ssh://x.com",
    ] {
        assert_eq!(
            projects.open_url(bad).expect_err(bad).code(),
            "shell.url-invalid",
            "{bad}"
        );
    }
    assert_eq!(
        *shell.opened.lock().expect("opened"),
        ["https://github.com/a/b/pull/1"]
    );
}
