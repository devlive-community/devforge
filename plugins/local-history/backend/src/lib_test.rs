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
