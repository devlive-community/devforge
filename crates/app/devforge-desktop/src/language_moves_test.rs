use super::*;

#[test]
fn servers_say_which_moves_they_ask_about() {
    let filters = |list: Value| json!({ "workspace": { "fileOperations": { "willRename": { "filters": list } } } });
    let typescript = filters(json!([
        { "scheme": "file", "pattern": { "glob": "**/*.{ts,js,tsx}", "matches": "file" } },
        { "scheme": "file", "pattern": { "glob": "**", "matches": "folder" } },
    ]));
    let file = Path::new("/p/src/a.tsx");
    assert!(asks_about(&typescript, file, false));
    assert!(!asks_about(&typescript, Path::new("/p/a.css"), false));
    assert!(asks_about(&typescript, Path::new("/p/src"), true));
    let rust = filters(json!([{ "pattern": { "glob": "**/*.rs" } }]));
    assert!(asks_about(&rust, Path::new("/p/src/lib.rs"), false));
    assert!(!asks_about(&rust, Path::new("/p/src"), true));
    assert!(!asks_about(&json!({}), file, false));
}

#[test]
fn a_package_goes_as_a_folder_where_its_new_place_is_free() {
    let dir = tempfile::tempdir().expect("dir");
    let root = dir.path();
    std::fs::create_dir_all(root.join("test/new")).expect("folder");
    let moved = |from: &str, to: &str| json!({ "path": root.join(from), "kind": "move", "to": root.join(to) });
    let mut changes = vec![
        moved("main/old/A.java", "main/new/A.java"),
        moved("test/old/ATest.java", "test/new/ATest.java"),
    ];
    let pairs = [
        (root.join("main/old"), root.join("main/new")),
        (root.join("test/old"), root.join("test/new")),
    ];
    whole_folders(&mut changes, &pairs);
    assert_eq!(
        changes,
        [
            moved("test/old/ATest.java", "test/new/ATest.java"),
            moved("main/old", "main/new"),
        ]
    );
}

#[test]
fn edits_of_several_providers_do_not_clash() {
    let set = |start: u64, end: u64, text: &str| json!({ "changes": [{ "path": "/a", "kind": "edit", "edits": [{ "start": start, "end": end, "text": text }] }] });
    let mut merged = Merged::default();
    merged.add(&set(3, 6, "one"));
    merged.add(&set(4, 8, "two"));
    merged.add(&set(6, 9, "three"));
    merged.add(&set(0, 0, "import"));
    merged.add(&set(0, 0, "import"));
    let texts: Vec<&str> = merged.edits[Path::new("/a")]
        .iter()
        .filter_map(|e| e["text"].as_str())
        .collect();
    assert_eq!(texts, ["one", "three", "import"]);
}
