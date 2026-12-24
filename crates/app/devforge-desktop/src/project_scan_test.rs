use std::collections::BTreeMap;
use std::fs;

use devforge_base::PluginId;

use super::matching;

fn id(name: &str) -> PluginId {
    PluginId::parse(&format!("org.example.{name}")).expect("id")
}

fn patterns(entries: &[(&str, &[&str])]) -> BTreeMap<PluginId, Vec<String>> {
    entries
        .iter()
        .map(|(name, globs)| (id(name), globs.iter().map(|g| (*g).to_string()).collect()))
        .collect()
}

#[test]
fn finds_files_at_any_depth_and_skips_output_and_hidden_folders() {
    let root = tempfile::tempdir().expect("temp");
    for file in [
        "app/core/pom.xml",
        ".java-version",
        "node_modules/x/build.gradle",
        ".git/Cargo.toml",
    ] {
        let path = root.path().join(file);
        fs::create_dir_all(path.parent().expect("parent")).expect("dir");
        fs::write(path, "").expect("file");
    }
    let found = matching(
        root.path(),
        &patterns(&[
            ("maven", &["**/pom.xml"]),
            ("versions", &[".java-version"]),
            ("gradle", &["**/build.gradle"]),
            ("cargo", &["**/Cargo.toml"]),
        ]),
    );
    assert_eq!(
        found.into_iter().collect::<Vec<_>>(),
        [id("maven"), id("versions")]
    );
}

#[test]
fn nothing_to_look_for_reads_nothing() {
    assert!(
        matching(
            std::path::Path::new("/does/not/exist"),
            &BTreeMap::<(), Vec<String>>::new()
        )
        .is_empty()
    );
}

#[test]
fn hidden_dependency_and_output_folders_are_not_the_projects_own() {
    for own in ["a.txt", ".env", "src/target.rs", "src/main/A.java"] {
        assert!(super::is_own(own), "{own}");
    }
    for other in [".git/config", "web/node_modules/x/i.js", "target/A.java"] {
        assert!(!super::is_own(other), "{other}");
    }
}
