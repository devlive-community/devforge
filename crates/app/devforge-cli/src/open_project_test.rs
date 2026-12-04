use super::open;

#[test]
fn opens_a_directory_and_shuts_down_cleanly() {
    let dir = tempfile::tempdir().expect("tempdir");
    let project = dir.path().join("shop");
    std::fs::create_dir(&project).expect("mkdir");

    let summary = open(&project, &dir.path().join("data")).expect("open");
    assert_eq!(summary.name, "shop");
    assert!(summary.modules.is_empty());
    assert!(summary.problems.is_empty());
    assert!(summary.clean_shutdown);
    assert!(summary.render_text().starts_with("shop ("));
    assert!(dir.path().join("data/devforge.db").is_file());
}

#[test]
fn reports_missing_paths_and_files() {
    let dir = tempfile::tempdir().expect("tempdir");
    let data = dir.path().join("data");
    assert_eq!(
        open(&dir.path().join("missing"), &data)
            .expect_err("missing")
            .code(),
        "cli.path.invalid"
    );
    let file = dir.path().join("pom.xml");
    std::fs::write(&file, "<project/>").expect("write");
    assert_eq!(
        open(&file, &data).expect_err("file").code(),
        "project.root.not-a-directory"
    );
}
