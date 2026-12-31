use std::fs;

use super::libraries;

const LOCK: &str = r#"
version = 4

[[package]]
name = "own"
version = "0.1.0"

[[package]]
name = "serde"
version = "1.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"

[[package]]
name = "gone"
version = "2.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
"#;

#[test]
fn crates_are_where_cargo_keeps_their_sources() {
    let dir = tempfile::tempdir().expect("temp");
    let (project, home) = (dir.path().join("project"), dir.path().join("cargo"));
    let kept = ["registry", "src", "index.crates.io-1", "serde-1.0.0"]
        .iter()
        .fold(home.clone(), |at, part| at.join(part));
    fs::create_dir_all(&kept).expect("crate");
    fs::create_dir_all(project.join("inner")).expect("project");
    fs::write(project.join("inner/Cargo.lock"), LOCK).expect("lock");
    let told = libraries(&project, Some(&home), None);
    let told = told["libraries"].as_array().expect("libraries");
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0]["name"], "serde 1.0.0");
    assert_eq!(told[0]["classes"][0], kept.to_str().expect("text"));
}
