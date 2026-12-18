use super::*;

#[test]
fn a_project_without_a_repository_shows_none() {
    let temp = tempfile::tempdir().expect("temp");
    let plugin = GitPlugin::with_git(PathBuf::from("/no/git"));
    // The project is in no repository; git is not even asked.
    let project = temp.path().join("plain");
    std::fs::create_dir_all(&project).expect("project");
    if repos::repositories(&project).is_empty() {
        assert_eq!(
            plugin.view(&project).expect("view"),
            json!({ "repositories": [] })
        );
    }
}

#[test]
fn the_view_lists_each_repository_with_its_changes() {
    let Ok(git) = Git::located() else {
        return;
    };
    let temp = tempfile::tempdir().expect("temp");
    let root = temp.path();
    git.run(root, &["init", "-q", "-b", "main"], None)
        .expect("init");
    std::fs::write(root.join("x.txt"), "x").expect("x");
    let view = GitPlugin::new().view(root).expect("view");
    let repository = &view["repositories"][0];
    assert_eq!(repository["branch"]["name"], "main");
    assert_eq!(repository["branch"]["commit"], Value::Null);
    assert_eq!(repository["changes"][0]["path"], "x.txt");
    assert_eq!(repository["changes"][0]["state"], "unversioned");
    assert_eq!(repository["changes"][0]["file"], json!(root.join("x.txt")));
}

#[test]
fn only_the_project_s_repositories_are_written() {
    let temp = tempfile::tempdir().expect("temp");
    std::fs::create_dir_all(temp.path().join("p/.git")).expect("git");
    let error = GitPlugin::repository(&temp.path().join("p"), &temp.path().join("other"))
        .expect_err("unknown");
    assert_eq!(error.code(), "git.repository-unknown");
}
