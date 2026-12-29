use super::{TestFolder, shared_start};

#[test]
fn its_files_are_read_and_it_is_named_from_the_project() {
    let dir = tempfile::tempdir().expect("temp");
    let path = dir.path().join("src/shop");
    std::fs::create_dir_all(&path).expect("folder");
    std::fs::write(path.join("a.sam"), "test").expect("write");
    let folder = TestFolder {
        project: dir.path().to_path_buf(),
        files: vec![path.join("gone.sam"), path.join("a.sam")],
        path,
    };
    assert_eq!(folder.name().as_deref(), Some("src/shop"));
    assert!(folder.has(|_, text| text == "test"));
    assert!(!folder.has(|_, text| text == "other"));
}

#[test]
fn names_share_whole_parts() {
    let of = |names: &[&str]| shared_start(names.iter().copied(), ".");
    assert_eq!(
        of(&["org.shop.cart", "org.shopping"]).as_deref(),
        Some("org")
    );
    assert_eq!(of(&["org.shop", "org.shop"]).as_deref(), Some("org.shop"));
    assert_eq!(of(&["org", ""]).as_deref(), Some(""));
    assert_eq!(of(&[]), None);
}
