use std::fs;
use std::path::Path;

use serde_json::Value;

use super::{Options, Page, SortBy};

/// A page of the tree as it usually is.
fn list(
    root: &Path,
    parent: Option<&str>,
    query: &str,
    offset: usize,
    limit: usize,
) -> devforge_base::Result<Page> {
    let usual = Options::default();
    super::list(root, parent, query, offset, limit, &usual, &|_| Vec::new())
}

/// The names in the folder `dir` of the project at `root`, shown with `options`.
fn shown(root: &Path, dir: &str, options: &Options) -> Vec<String> {
    let dir = root.join(dir).display().to_string();
    let left_out = |folders: &[std::path::PathBuf]| {
        let build = folders.iter().filter(|folder| folder.ends_with("build"));
        build.cloned().collect()
    };
    let page = super::list(root, Some(&dir), "", 0, 100, options, &left_out).expect("page");
    names(&page.items)
}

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

#[test]
fn packages_that_only_lead_to_another_share_a_row() {
    let temp = tempfile::tempdir().expect("temp");
    let root = temp.path();
    let shop = root.join("src/main/java/com/example/shop");
    fs::create_dir_all(shop.join("order")).expect("dir");
    fs::write(shop.join("Shop.java"), "x").expect("file");
    fs::create_dir_all(root.join("src/main/resources/static/img")).expect("dir");
    let options = Options::default();
    assert_eq!(
        shown(root, "src/main/java", &options),
        ["com.example.shop/"]
    );
    assert_eq!(
        shown(root, "src/main/java/com/example/shop", &options),
        ["order", "Shop.java"]
    );
    // Only packages: other folders each have their own row.
    assert_eq!(shown(root, "src/main/resources", &options), ["static/"]);
    assert_eq!(shown(root, "src", &options), ["main/"]);
    let apart = Options {
        compact: false,
        ..Options::default()
    };
    assert_eq!(shown(root, "src/main/java", &apart), ["com/"]);
}

#[test]
fn files_come_in_the_order_asked_for() {
    let temp = tempfile::tempdir().expect("temp");
    let root = temp.path();
    fs::create_dir(root.join("lib")).expect("dir");
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    for (name, at) in [("b.rs", 1), ("a.txt", 3), ("c.md", 2)] {
        let file = fs::File::create(root.join(name)).expect("file");
        file.set_modified(old + std::time::Duration::from_secs(at))
            .expect("time");
    }
    let by = |sort| Options {
        sort,
        ..Options::default()
    };
    assert_eq!(
        shown(root, "", &by(SortBy::Name)),
        ["lib", "a.txt", "b.rs", "c.md"]
    );
    assert_eq!(
        shown(root, "", &by(SortBy::Type)),
        ["lib", "c.md", "b.rs", "a.txt"]
    );
    assert_eq!(
        shown(root, "", &by(SortBy::Modified)),
        ["lib", "a.txt", "c.md", "b.rs"]
    );
    let mixed = Options {
        folders_first: false,
        ..Options::default()
    };
    assert_eq!(shown(root, "", &mixed), ["a.txt", "b.rs", "c.md", "lib"]);
}

#[test]
fn folders_left_out_and_details_are_shown_as_the_settings_say() {
    let temp = tempfile::tempdir().expect("temp");
    let root = temp.path();
    fs::create_dir(root.join("build")).expect("dir");
    fs::write(root.join("a.txt"), "four").expect("file");
    assert_eq!(shown(root, "", &Options::default()), ["build", "a.txt"]);
    let values = serde_json::json!({
        "project-view.showExcluded": false,
        "project-view.fileDetails": true,
        "project-view.sortBy": "modified",
    });
    let options = Options::read(values.as_object().expect("values"));
    assert_eq!(shown(root, "", &options), ["a.txt"]);
    assert!(options.compact && options.sort == SortBy::Modified);
    let page = super::list(root, None, "", 0, 9, &options, &|_| Vec::new()).expect("page");
    let file = page.items.last().expect("file");
    assert_eq!(file["size"], 4);
    assert!(file["modified"].as_u64().is_some_and(|at| at > 0));
}

#[test]
fn a_file_being_saved_has_no_row() {
    let dir = tempfile::tempdir().expect("tempdir");
    let folder = dir.path().join("src");
    fs::create_dir(&folder).expect("dir");
    fs::write(folder.join(".devforge-save-x1"), "half").expect("write");
    let page = list(dir.path(), None, "", 0, 10).expect("page");
    assert_eq!(page.total, 1);
    assert_eq!(page.items[0]["hasChildren"], false);
    let inside = folder.display().to_string();
    let page = list(dir.path(), Some(&inside), "", 0, 10).expect("page");
    assert_eq!(page.total, 0);
}
