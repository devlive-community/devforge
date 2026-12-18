use super::*;

#[test]
fn a_project_in_a_repository_has_that_one() {
    let temp = tempfile::tempdir().expect("temp");
    std::fs::create_dir_all(temp.path().join(".git")).expect("git");
    std::fs::create_dir_all(temp.path().join("app/src")).expect("app");
    assert_eq!(
        repositories(&temp.path().join("app")),
        vec![temp.path().to_path_buf()]
    );
}

#[test]
fn a_project_of_repositories_has_each() {
    let temp = tempfile::tempdir().expect("temp");
    let project = temp.path().join("all");
    for name in ["a", "b"] {
        std::fs::create_dir_all(project.join(name).join(".git")).expect("git");
    }
    let mut found = repositories(&project);
    found.sort();
    assert_eq!(found, vec![project.join("a"), project.join("b")]);
}

#[test]
fn paths_stay_inside_the_repository() {
    let root = Path::new("/r");
    assert_eq!(file_in(root, "a/b.txt"), Some(root.join("a/b.txt")));
    assert_eq!(file_in(root, "../x"), None);
    assert_eq!(file_in(root, "/etc/passwd"), None);
    assert_eq!(file_in(root, ""), None);
}
