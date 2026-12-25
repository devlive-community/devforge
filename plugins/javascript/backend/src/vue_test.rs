use std::fs;

use super::*;

#[test]
fn the_checker_of_a_package_of_the_project_is_found() {
    let dir = tempfile::tempdir().expect("project");
    let root = dir.path();
    let install = |folder: &str, version: &str| {
        let package = root.join(folder).join("node_modules/vue-tsc");
        fs::create_dir_all(&package).expect("folder");
        let text = format!(r#"{{ "version": "{version}" }}"#);
        fs::write(package.join("package.json"), text).expect("package");
        package
    };
    assert_eq!(checker(root), None);
    install("old", "1.8.27");
    assert_eq!(checker(root), None, "too old");
    let inner = install("core/web", "3.3.11");
    assert_eq!(checker(root), Some(inner));
    let own = install(".", "2.2.12");
    assert_eq!(
        checker(root).map(|p| fs::canonicalize(p).expect("there")),
        Some(fs::canonicalize(own).expect("there"))
    );

    let node = |name: &str| Some(PathBuf::from("/bin").join(name));
    let answer = answer(root, Path::new("/p/vue-tsc"), &node).expect("answer");
    assert_eq!(answer["command"], json!(node("node")));
    assert_eq!(answer["args"][1], "/p/vue-tsc");
    let script = fs::read_to_string(answer["args"][0].as_str().expect("path")).expect("script");
    assert!(script.contains("textDocument/completion"));
    let missing = super::answer(root, Path::new("/p"), &|_| None).expect_err("no Node.js");
    assert_eq!(missing.code(), "javascript.program-missing");
}
