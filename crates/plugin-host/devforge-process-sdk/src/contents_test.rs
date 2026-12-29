use super::matching;

#[test]
fn a_project_is_told_by_the_names_of_its_files() {
    let temp = tempfile::tempdir().expect("temp");
    for path in [
        "app/main.py",
        "node_modules/x/package.json",
        ".hidden/pom.xml",
        "env/pyvenv.cfg",
        "env/lib/tool.rb",
    ] {
        let path = temp.path().join(path);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("dir");
        std::fs::write(path, "").expect("write");
    }
    let of = |patterns: &[&str]| patterns.iter().map(|p| (*p).to_string()).collect();
    let wanted = [
        of(&["pyproject.toml", "*.py"]),
        of(&["package.json"]),
        of(&["pom.xml", "*.java"]),
        of(&["*.rb"]),
        of(&[]),
    ];
    assert_eq!(
        matching(temp.path(), &wanted),
        [Some(1), None, None, None, None]
    );
}
