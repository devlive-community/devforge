use std::path::Path;

use serde_json::{Map, Value, json};

use super::{Nested, project_roots};

fn touch(path: &Path) {
    std::fs::create_dir_all(path.parent().expect("parent")).expect("dir");
    std::fs::write(path, "").expect("write");
}

fn is_maven(dir: &Path) -> bool {
    dir.join("pom.xml").is_file()
}

#[test]
fn projects_below_are_found_at_any_depth_unless_bounded_or_turned_off() {
    let dir = tempfile::tempdir().expect("temp");
    let root = dir.path();
    touch(&root.join("backend/pom.xml"));
    touch(&root.join("backend/core/pom.xml"));
    touch(&root.join("a/b/c/d/pom.xml"));
    touch(&root.join("frontend/node_modules/x/pom.xml"));
    touch(&root.join(".hidden/pom.xml"));
    assert_eq!(
        project_roots(root, Nested::default(), is_maven),
        [root.join("a/b/c/d"), root.join("backend")],
        "a module's folder belongs to its project; hidden and output folders are skipped"
    );
    let shallow = Nested {
        enabled: true,
        depth: Some(2),
    };
    assert_eq!(
        project_roots(root, shallow, is_maven),
        [root.join("backend")]
    );
    let off = Nested {
        enabled: false,
        depth: None,
    };
    assert!(project_roots(root, off, is_maven).is_empty());
    touch(&root.join("pom.xml"));
    assert_eq!(
        project_roots(root, off, is_maven),
        [root.to_path_buf()],
        "the project itself counts whatever the settings"
    );
}

#[test]
fn the_settings_say_whether_and_how_deep_to_look() {
    let values =
        |pairs: Value| -> Map<String, Value> { pairs.as_object().cloned().unwrap_or_default() };
    assert_eq!(
        Nested::from_settings("maven", &Map::new()),
        Nested::default()
    );
    assert_eq!(
        Nested::from_settings(
            "maven",
            &values(json!({ "maven.nestedProjects": false, "maven.nestedProjectsDepth": 3 }))
        ),
        Nested {
            enabled: false,
            depth: Some(3)
        }
    );
    assert_eq!(
        Nested::from_settings("maven", &values(json!({ "maven.nestedProjectsDepth": 0 }))).depth,
        None,
        "0 means no bound"
    );
    assert_eq!(
        Nested::keys("gradle"),
        ["gradle.nestedProjects", "gradle.nestedProjectsDepth"]
    );
}
