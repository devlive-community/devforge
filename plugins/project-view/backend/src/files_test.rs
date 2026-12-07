use std::fs;
use std::path::Path;

use serde_json::Value;

use super::list;

fn tree(root: &Path) {
    for (path, dir) in [
        ("src", true),
        ("src/main", true),
        ("src/main/App.java", false),
        ("src/main/util", true),
        ("src/main/util/Text.java", false),
        ("docs", true),
        ("docs/guide.md", false),
        ("empty", true),
        (".git", true),
        (".git/HEAD", false),
        ("README.md", false),
        ("build.gradle", false),
        ("Zeta.txt", false),
    ] {
        let full = root.join(path);
        if dir {
            fs::create_dir_all(full).expect("dir");
        } else {
            fs::write(full, "x").expect("file");
        }
    }
}

fn names(items: &[Value]) -> Vec<String> {
    items
        .iter()
        .map(|i| {
            let name = i["name"].as_str().unwrap_or_default().to_string();
            if i["hasChildren"] == Value::Bool(true) {
                format!("{name}/")
            } else {
                name
            }
        })
        .collect()
}

#[test]
fn lists_folders_first_without_vcs_metadata() {
    let temp = tempfile::tempdir().expect("temp");
    tree(temp.path());
    let top = list(temp.path(), None, "", 0, 100).expect("top");
    assert_eq!(
        names(&top.items),
        [
            "docs/",
            "empty",
            "src/",
            "build.gradle",
            "README.md",
            "Zeta.txt"
        ]
    );
    assert_eq!(top.items[0]["kind"], "dir");
    assert_eq!(top.items[0]["icon"], "folder");
    assert_eq!(top.items[3]["icon"], "file");
    assert_eq!(top.items[4]["icon"], "file-text");

    let src = top.items[2]["id"].as_str().expect("id").to_string();
    let main = list(temp.path(), Some(&src), "", 0, 100).expect("src");
    assert_eq!(names(&main.items), ["main/"]);
    let page = list(temp.path(), None, "", 2, 2).expect("page");
    assert_eq!(names(&page.items), ["src/", "build.gradle"]);
    assert_eq!(page.total, 6);
}

#[test]
fn searches_keep_folders_leading_to_matches() {
    let temp = tempfile::tempdir().expect("temp");
    tree(temp.path());
    let found = list(temp.path(), None, "text", 0, 100).expect("search");
    assert_eq!(names(&found.items), ["src/"]);
    let readme = list(temp.path(), None, "readme", 0, 100).expect("readme");
    assert_eq!(names(&readme.items), ["README.md"]);
    assert!(
        list(temp.path(), None, "head", 0, 100)
            .expect("hidden")
            .items
            .is_empty()
    );
}

#[test]
fn refuses_folders_outside_the_project() {
    let temp = tempfile::tempdir().expect("temp");
    let project = temp.path().join("project");
    fs::create_dir_all(project.join("a")).expect("dir");
    fs::create_dir_all(temp.path().join("secret")).expect("dir");
    let outside = temp.path().join("secret").display().to_string();
    let escape = project.join("a/../../secret").display().to_string();
    for parent in [
        outside,
        escape,
        project.join("missing").display().to_string(),
    ] {
        assert_eq!(
            list(&project, Some(&parent), "", 0, 10)
                .expect_err(&parent)
                .code(),
            "view.item.unknown"
        );
    }
}
