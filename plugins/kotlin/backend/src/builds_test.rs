use std::fs;

use super::below;

#[test]
fn builds_below_a_folder_that_is_none_are_found() {
    let dir = tempfile::tempdir().expect("temp");
    let root = dir.path();
    for file in [
        "android/settings.gradle.kts",
        "android/app/build.gradle.kts",
        "apps/server/pom.xml",
        "node_modules/x/build.gradle",
        ".cache/y/build.gradle",
        "ios/App.swift",
    ] {
        let path = root.join(file);
        fs::create_dir_all(path.parent().expect("folder")).expect("folder");
        fs::write(path, "").expect("write");
    }
    assert_eq!(
        below(root),
        [root.join("android"), root.join("apps").join("server")],
        "a module belongs to its build"
    );
    fs::write(root.join("settings.gradle"), "").expect("write");
    assert!(below(root).is_empty(), "the project is the build");
}
