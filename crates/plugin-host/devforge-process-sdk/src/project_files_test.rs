use super::*;

#[test]
fn files_are_found_by_name_and_read_again_when_they_change() {
    let dir = tempfile::tempdir().expect("dir");
    let write = |path: &str, text: &str| {
        let path = dir.path().join(path);
        std::fs::create_dir_all(path.parent().expect("folder")).expect("folders");
        std::fs::write(&path, text).expect("written");
        path
    };
    let a = write("a/a.x", "one");
    let b = write("b.x", "b");
    write("a.y", "other");
    write("node_modules/c.x", "not ours");
    let files = ProjectFiles::new(|name| name.ends_with(".x"), |_, text| text.to_string());
    let all = |unsaved: &Texts| -> Vec<String> {
        let read = files.all(Some(dir.path()), &b, "typed", unsaved);
        read.iter().map(|text| text.to_string()).collect()
    };
    assert_eq!(all(&Texts::new()), ["typed", "one"]);
    std::fs::write(&a, "longer").expect("written");
    assert_eq!(all(&Texts::new()), ["typed", "longer"]);
    assert_eq!(
        all(&Texts::from([(a, "unsaved".to_string())])),
        ["typed", "unsaved"]
    );
}
