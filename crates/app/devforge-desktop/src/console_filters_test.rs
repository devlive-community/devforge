use serde_json::json;

use super::*;

fn plugin() -> PluginId {
    PluginId::parse("org.example.sample").expect("id")
}

fn place(file: &str, package: Option<&str>) -> Place {
    Place {
        file: file.into(),
        package: package.map(str::to_string),
        near: false,
    }
}

#[test]
fn a_pattern_must_be_one_and_name_the_file() {
    let good = json!({ "id": "a", "pattern": r"(?<file>\w+\.x):(?<line>\d+)" });
    let filter = console_filter(&plugin(), &good).expect("good");
    assert_eq!(filter.id, "org.example.sample.a");
    for bad in [
        json!({ "id": "a" }),
        json!({ "id": "a", "pattern": "(" }),
        json!({ "id": "a", "pattern": r"(?<line>\d+)" }),
        json!({ "id": "a", "pattern": r"(?<file>\w*)" }),
        json!({ "id": "a", "pattern": r"(?<file>\w+)", "impl": "x" }),
    ] {
        let error = console_filter(&plugin(), &bad).expect_err("bad");
        assert_eq!(error.code(), "plugin.contribution.invalid", "{bad}");
    }
}

#[test]
fn places_are_found_by_package_and_name() {
    let temp = tempfile::tempdir().expect("temp");
    let root = temp.path();
    let files: Vec<(String, String)> = [
        "deep/copy/src/com/example/Main.java",
        "src/com/example/Main.java",
        "src/com/example/ArrayList.java",
        "src/xcom/example/Other.java",
        "Top.java",
    ]
    .iter()
    .map(|path| {
        let name = path.rsplit('/').next().unwrap_or(path);
        ((*path).to_string(), name.to_string())
    })
    .collect();
    let find = |file: &str, package: Option<&str>| locate(root, &files, &place(file, package));
    assert_eq!(
        find("Main.java", Some("com.example.")),
        Some(root.join("src/com/example/Main.java"))
    );
    assert_eq!(find("Top.java", Some("")), Some(root.join("Top.java")));
    // A library's class of the same name is not the project's, nor is half a folder's name.
    assert_eq!(find("ArrayList.java", Some("java.util.")), None);
    assert_eq!(find("Other.java", Some("com.example.")), None);
    assert_eq!(
        find("./src/com/example/Main.java", None),
        Some(root.join("src/com/example/Main.java"))
    );

    let real = root.join("Real.java");
    std::fs::write(&real, "").expect("real");
    let named = real.display().to_string();
    assert_eq!(find(&named, None), Some(real));
    assert_eq!(find(&format!("{named}x"), None), None);
}

#[test]
fn filters_go_with_their_plugin() {
    let filters = ConsoleFilters::default();
    let payload = json!({ "id": "a", "pattern": r"(?<file>\w+)" });
    let filter = console_filter(&plugin(), &payload).expect("filter");
    filters.add(filter.clone());
    filters.add(filter);
    assert_eq!(filters.list().len(), 1);
    filters.remove_plugin(&plugin());
    assert!(filters.list().is_empty());
}

#[test]
fn a_path_is_looked_for_from_the_folder_the_program_ran_in() {
    let temp = tempfile::tempdir().expect("temp");
    let folder = temp.path().join("module");
    std::fs::create_dir_all(folder.join("src")).expect("folders");
    std::fs::write(folder.join("src/a.txt"), "a").expect("file");
    std::fs::write(temp.path().join("top.txt"), "top").expect("file");
    let find = |file: &str| locate_from(&folder, &place(file, None));
    assert_eq!(find("src/a.txt"), Some(folder.join("src/a.txt")));
    assert_eq!(find("./src/../src/a.txt"), Some(folder.join("src/a.txt")));
    assert_eq!(find("../top.txt"), Some(temp.path().join("top.txt")));
    // A folder is no file, and a class of a package is not looked for by its name alone.
    assert_eq!(find("src"), None);
    assert_eq!(find(""), None);
    assert_eq!(
        locate_from(&folder.join("src"), &place("a.txt", Some("com.example"))),
        None
    );
}
