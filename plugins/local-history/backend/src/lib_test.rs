use super::*;

#[test]
fn text_files_are_snapshotted_and_can_be_compared_and_restored() {
    let data = tempfile::tempdir().expect("data");
    let project = tempfile::tempdir().expect("project");
    let plugin = HistoryPlugin::in_dir(data.path());
    let file = project.path().join("Main.java");
    std::fs::write(&file, "class A {}\n").expect("write");
    assert!(plugin.snapshot(None, &file, Label::Open).expect("open"));
    assert!(!plugin.snapshot(None, &file, Label::Save).expect("same"));
    std::fs::write(&file, "class B {}\n").expect("write");
    assert!(plugin.snapshot(None, &file, Label::Save).expect("save"));

    let listed = plugin
        .handle(
            None,
            Some(project.path()),
            "history",
            json!({ "path": file }),
        )
        .expect("history");
    let entries = listed["entries"].as_array().expect("entries");
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[1]["label"], "open");
    let first = entries[1]["id"].as_i64().expect("id");
    let compared = plugin
        .handle(
            None,
            Some(project.path()),
            "compare",
            json!({ "id": first }),
        )
        .expect("compare");
    assert_eq!(compared["before"], "class A {}\n");
    assert_eq!(compared["after"], "class B {}\n");

    // Restoring keeps what the file was, then takes the snapshot's content back.
    std::fs::write(&file, "class C {}\n").expect("write");
    plugin
        .handle(
            None,
            Some(project.path()),
            "restore",
            json!({ "id": first }),
        )
        .expect("restore");
    assert_eq!(
        std::fs::read_to_string(&file).expect("read"),
        "class A {}\n"
    );
    let after = plugin
        .handle(
            None,
            Some(project.path()),
            "history",
            json!({ "path": file }),
        )
        .expect("history");
    let labels: Vec<&str> = after["entries"]
        .as_array()
        .expect("entries")
        .iter()
        .map(|e| e["label"].as_str().unwrap_or_default())
        .collect();
    assert_eq!(labels, ["save", "restore", "save", "open"]);

    // Only files of the caller's project are restored.
    let elsewhere = tempfile::tempdir().expect("elsewhere");
    assert_eq!(
        plugin
            .handle(
                None,
                Some(elsewhere.path()),
                "restore",
                json!({ "id": first })
            )
            .expect_err("outside")
            .code(),
        "history.outside-project"
    );
}

#[test]
fn binary_large_and_missing_files_are_left_out() {
    let data = tempfile::tempdir().expect("data");
    let plugin = HistoryPlugin::in_dir(data.path());
    let binary = data.path().join("a.class");
    std::fs::write(&binary, [0xca, 0xfe, 0, 0]).expect("write");
    assert!(!plugin.snapshot(None, &binary, Label::Open).expect("binary"));
    let large = data.path().join("big.txt");
    std::fs::write(&large, vec![b'a'; MAX_SIZE + 1]).expect("write");
    assert!(!plugin.snapshot(None, &large, Label::Save).expect("large"));
    assert!(
        !plugin
            .snapshot(None, &data.path().join("none.txt"), Label::Open)
            .expect("missing")
    );
    assert!(
        !plugin
            .snapshot(None, Path::new("relative.txt"), Label::Open)
            .expect("relative")
    );
    assert!(is_text(b"plain"));
}

#[test]
fn without_a_data_folder_nothing_is_kept() {
    let plugin = HistoryPlugin::new();
    if std::env::var_os("DEVFORGE_PLUGIN_DATA").is_some() {
        return;
    }
    let temp = tempfile::tempdir().expect("temp");
    let file = temp.path().join("a.txt");
    std::fs::write(&file, "a").expect("write");
    assert_eq!(
        plugin
            .snapshot(None, &file, Label::Open)
            .expect_err("no data")
            .code(),
        "history.no-data"
    );
}

#[test]
fn deleted_files_come_back_together_and_moved_ones_keep_their_history() {
    let data = tempfile::tempdir().expect("data");
    let project = tempfile::tempdir().expect("project");
    let root = project.path();
    let plugin = HistoryPlugin::in_dir(data.path());
    let write = |path: &str, text: &str| {
        let file = root.join(path);
        std::fs::create_dir_all(file.parent().expect("parent")).expect("folder");
        std::fs::write(&file, text).expect("write");
        file
    };
    let ask = |method: &str, params: Value| plugin.handle(None, Some(root), method, params);
    let a = write("src/a.txt", "a");
    write("src/deep/b.txt", "b");
    write("src/node_modules/c.txt", "c");
    let other = write("srcs.txt", "beside");
    // Opened before, so its newest snapshot already has what it is.
    assert!(plugin.snapshot(None, &a, Label::Open).expect("open"));
    assert!(plugin.snapshot(None, &other, Label::Open).expect("open"));
    assert_eq!(plugin.deleting(None, &[root.join("src")]).expect("keep"), 2);
    std::fs::remove_dir_all(root.join("src")).expect("delete");

    let deleted = ask("folder", json!({ "deleted": true })).expect("deleted");
    let entries = deleted["entries"].as_array().expect("entries");
    assert_eq!(entries.len(), 2);
    assert!(entries.iter().all(|e| e["gone"] == true));
    let under = ask("folder", json!({ "path": root.join("src") })).expect("folder");
    assert_eq!(under["entries"].as_array().expect("entries").len(), 3);

    // One is there again already: it stays as it is.
    write("src/a.txt", "newer");
    let time = entries[0]["time"].clone();
    let back = ask("restoreDeleted", json!({ "time": time })).expect("restore");
    assert_eq!(back["restored"], 1);
    assert_eq!(std::fs::read_to_string(&a).expect("a"), "newer");
    assert_eq!(
        std::fs::read_to_string(root.join("src/deep/b.txt")).expect("b"),
        "b"
    );
    assert!(!root.join("src/node_modules").exists());

    let store = plugin.store().expect("store");
    store
        .moved(&root.join("src"), &root.join("lib"))
        .expect("moved");
    assert_eq!(store.list(&root.join("lib/a.txt")).expect("list").len(), 2);
    assert_eq!(store.list(&a).expect("list").len(), 0);
    assert_eq!(store.list(&other).expect("list").len(), 1);
}

#[test]
fn moments_are_named() {
    let data = tempfile::tempdir().expect("data");
    let project = tempfile::tempdir().expect("project");
    let plugin = HistoryPlugin::in_dir(data.path());
    let ask =
        |method: &str, params: Value| plugin.handle(None, Some(project.path()), method, params);
    ask("mark", json!({ "name": " before the rewrite " })).expect("mark");
    let error = ask("mark", json!({ "name": " " })).expect_err("no name");
    assert_eq!(error.code(), "history.no-name");
    let shown = ask("folder", json!({})).expect("folder");
    assert_eq!(shown["marks"][0]["name"], "before the rewrite");
}
