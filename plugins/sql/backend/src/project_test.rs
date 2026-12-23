use super::Projects;

#[test]
fn a_projects_scripts_are_read_and_read_again_once_changed() {
    let dir = tempfile::tempdir().expect("temp");
    let root = dir.path();
    let write = |name: &str, text: &str| {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("folder");
        std::fs::write(&path, text).expect("write");
        path
    };
    write("db/a.sql", "CREATE TABLE a (id int);");
    write("target/b.sql", "CREATE TABLE b (id int);");
    write(".hidden/c.sql", "CREATE TABLE c (id int);");
    let own = write("own.SQL", "CREATE TABLE saved (id int);");
    let projects = Projects::default();
    let names = |root| -> Vec<String> {
        projects
            .catalog(root, &own, "CREATE TABLE typed (id int);", None)
            .tables(None)
            .iter()
            .map(|t| t.name.name.clone())
            .collect()
    };
    assert_eq!(names(Some(root)), ["a", "typed"]);
    write(
        "db/a.sql",
        "CREATE TABLE a (id int); CREATE TABLE a2 (id int);",
    );
    assert_eq!(names(Some(root)), ["a", "a2", "typed"]);
    assert_eq!(names(None), ["typed"]);
}
