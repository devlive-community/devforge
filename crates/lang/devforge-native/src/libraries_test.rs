use std::fs;

use super::{answer, named};

#[test]
fn files_are_found_below_a_project_but_not_in_what_builds_make() {
    let dir = tempfile::tempdir().expect("temp");
    let root = dir.path();
    for folder in ["b", "a/deep", "target/x", ".hidden", "node_modules/y"] {
        fs::create_dir_all(root.join(folder)).expect("folder");
        fs::write(root.join(folder).join("x.lock"), "").expect("file");
    }
    fs::write(root.join("x.lock"), "").expect("file");
    let found = named(root, "x.lock");
    let expected = ["x.lock", "b/x.lock", "a/deep/x.lock"].map(|path| root.join(path));
    assert_eq!(found, expected);
}

#[test]
fn folders_that_are_not_there_are_left_out_and_none_is_told_twice() {
    let dir = tempfile::tempdir().expect("temp");
    let folder = dir.path().to_path_buf();
    let told = answer(
        None,
        [
            ("a 1".to_string(), folder.clone()),
            ("a 1".to_string(), folder.clone()),
            ("gone".to_string(), folder.join("gone")),
        ],
    );
    let libraries = told["libraries"].as_array().expect("libraries");
    assert_eq!(libraries.len(), 1);
    assert_eq!(libraries[0]["name"], "a 1");
}
